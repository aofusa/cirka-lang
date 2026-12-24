# テストとデバッグ

[目次 (README)](../README.md) | 前: [06-ffi-and-interop.md](06-ffi-and-interop.md) | 次: [../syntax/legacy-vs-v2.md](../syntax/legacy-vs-v2.md)

この章では、ソースの中にテストを書く方法と、リークや誤りを調べる方法、ビルドなしで動かすインタプリタ (`--interp`) と REPL の使い方を学びます。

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

## 6. インタプリタと REPL

ここまでの `cirka run`・`cirka test` は、プログラムをネイティブの実行ファイルにしてから動かします。`--interp` を付けると、実行ファイルを作らずに、
同じ MIR を機械 (VM かインタプリタ) で動かします。LLVM IR は作らず、リンクもプロセスの起動もしません。型と証明は MIR の前に消えているので、動かすのも消した後のコードです。
`-O0`・`-O1`・`-O2`・`--error-format=`・`--contracts=` などは、`--interp` なしと同じに使えます。`--` より後は、プログラムの引数です。

```sh
cirka run --interp hello.cirka               # VM (既定) で動かす
cirka run --interp=safe hello.cirka          # 参照インタプリタで動かす
cirka test --interp digits.cirka             # test をテストごとのプロセスなしで動かす
cirka test --interp --filter=private digits.cirka
cirka run --interp hello.cirka -- a b        # `--` の後ろはプログラムの引数
```

| モード | 動かすもの | 向いている場面 |
|--------|------------|----------------|
| `--interp` (`--interp=fast`) | バイトコードの VM | ふつうの実行・編集中の確認 |
| `--interp=safe` | 参照インタプリタ | 解放後の使用・二重解放・リークを調べるとき (遅い) |

`safe` は、メモリの誤りを必ず調べ、リークを必ず標準エラー出力に報告します (`cirka: N objects leaked`)。`fast` は、`CIRKA_LEAK_CHECK=1` のときだけリークを報告し、
解放した枠を使い回すので、解放後の使用を必ずは見つけません。`cirka test --interp` は、どちらのモードでもリークを調べ、リークのあるテストを失敗にします。
終了コードと `cirka test` の報告の形 (`running N tests`・`test … ok`・`test result: …`) は、ネイティブと同じです。

`--interp` は、何も作らないコマンドやネイティブのためのオプションとは組めません (使い方の誤りで、終了コードは 2): `build`・`check`・`-o`・`--emit=llvm`・`-l`・`-L`・`-Wl,`・`--runtime=`・`--unwind`。

このガイドの完全なプログラムは、`native` の印の付いた 3 つを除いて、`--interp` とネイティブの両方で動かして、同じ出力になることを確かめてあります (印は [README](../README.md) の表にあります)。

### ファイルを監視する: `--watch`

```sh
cirka run --interp --watch hello.cirka
cirka test --interp --watch digits.cirka
achc run --interp --watch Main.hs
```

`--watch` は、`--interp` を付けた `run` と `test` だけで使えます (ほかは使い方の誤りです)。実行が終わると、約 200 ms ごとにソースのファイルを調べ、
変わったら (保存が終わるのを待ってから) 検査と実行をやり直します。実行の間には、標準エラー出力に `--- cirka: a source file changed, running again ---` を 1 行書きます
(`--error-format=json` では `{"type":"watch","event":"rerun"}`)。

- 見るのは、入力のファイル・フロントエンドが読んだ `import` 先のファイル (付属のライブラリも含む)、パッケージなら `cirka.toml` (aCHC は `achc.toml`) です。
- 誤り (診断・失敗したテスト・プログラムの終了コード) では止まりません。直して保存すれば、もう一度動きます。
- 終わるには Ctrl-C を押します。`CIRKA_WATCH_RUNS=N` を付けると、N 回目の実行の後に、その実行の終了コードで終わります (スクリプトやテスト向けです)。

### 対話的に動かす: `cirka repl`

`cirka repl` は、標準入力から入力を読み、定義を足し、式を評価します。プログラムは `--interp` と同じ機械で動き、`--interp=safe` も選べます。
v2 の構文だけを読みます。`cirka repl Shapes.cirka` のように `FILE` を渡すと、最初にそのファイルを読み込みます。

```sh
cirka repl                          # 端末では `> ` のプロンプトが出る
cirka repl --interp=safe
cirka repl Shapes.cirka             # 最初に :load する
printf 'fn f(x : Int) -> Int { x + 1 }\nf 1\n' | cirka repl   # パイプでは、バナーもプロンプトもない
```

次の会話は、`>` の行が入力で、それ以外が出力です (入力が続く行は `| ` で始めます)。この記録は、doctest が `cirka repl` のセッションに入力を流して、出力を検査しています。

```cirka-repl
> fn double(x : Int) -> Int { x * 2 }
> let n = double 21
> n
42
> double n
84
> putStrLn "hello"
hello
> :type double 3
double 3 : Int
```

- **定義と式**: `fn`・`data`・`trait`・`impl`・`effect`・`extern`・`test "…"` (前に `private`・`total` など) は定義、`import` は import、`let x = e` (`let x : T = e`) は値、それ以外は式です。
  式の型が `IO …` なら実行して結果を捨て、そうでなければ値を表示します。値は、`Show` があれば `print` と同じに表示し、なければ評価だけして `<value> : T` と表示します。
- **複数の行**: 入力は行の終わりで終わります。ただし、`(`・`[`・`{` が閉じていない間と、行の最後が `=` のときは、次の行に続きます (閉じ忘れたときは、空行で抜けます)。
  `:{` から `:}` までの行は、1 つの入力です。
- **定義の置き換え**: 同じ名前の定義を入力すると、前の定義 (を定義した入力ごと) が置き換わります。新しい定義のもとで検査を通らなくなった定義は取り除かれ、標準エラー出力に
  ``note: `g` (line 2) is removed: it does not check with the new definition`` のような注記が出ます。誤りのある定義は足されず、セッションはそのままです。
- **予約された名前**: `it` と `main` は REPL が生成するモジュールの名前なので、定義できません (``cirka: `it` cannot be defined in the repl``)。
- **誤り**: 診断は標準エラー出力に出て、ループは続きます。位置は標準入力の行を指します (`<repl>:3:5` は 3 行目の 5 列目)。出力が標準出力、診断が標準エラー出力なので、パイプで分けられます。

```cirka-repl
> :{
| fn sumTo(n : Int) -> Int {
|   if (n == 0) { 0 } else { n + sumTo (n - 1) }
| }
| :}
> sumTo 4
10
> fn f(x : Int) -> Int { x + 1 }
> fn g(x : Int) -> Int { f x * 10 }
> g 1
20
> fn f(x : Int) -> Int { x + 2 }
> g 1
30
> data Shape { Circle Int; }
> Circle 1
<value> : Shape
> :check
ok
```

コマンドは 1 行で、`:` で始まります。

| コマンド | 内容 |
|----------|------|
| `:type EXPR` (`:t`) | 式の型を `式 : 型` の形で表示します |
| `:check` | セッションを `cirka check` と同じに検査します (ソースの `test` も検査します)。誤りがなければ `ok` と表示します |
| `:verify` | 契約を `verify` にして `:check` します (Z3 が要ります) |
| `:load FILE` (`:l`) | ファイルを基にします。それまでの import と定義は捨てます。検査を通らなければ、セッションはそのままです |
| `:reload` (`:r`) | 基のファイルを読み直します。定義は残ります。通らなければ前のテキストのままです |
| `:stats` | 最後の評価の確保数・解放数・同時に生きていた最大数・リーク・ステップ数を表示します (評価の前は `no evaluation yet`) |
| `:help` | コマンドの一覧を表示します |
| `:quit` (`:q`) | 終わります (入力の終わりも同じです)。終了コードは 0 です |

```cirka-repl
> :stats
no evaluation yet
> 1 + 1
2
```

セッションが定義した名前は、`:load` したモジュールの同じ名前を隠します。`:load` した後にファイルを書き換えたら、`:reload` で読み直します。
`cirka repl` が受け付けるオプションは、`-O0`・`-O1`・`-O2` (`-O3` と `--release` は `-O2` と同じ)・`--interp[=fast|safe]`・`--time-passes`・`--error-format=`・`--NAME=VALUE` (フロントエンドのオプション。`--contracts=check` など) です。
`build` やネイティブの実行のオプション (`--runtime=`・`--build-dir=`・`--dump=`・`--emit=`・`-o`・`-l` など) は、使い方の誤り (終了コード 2) です。

`achc repl` も同じ形です。`:verify` は使えません。宣言は Haskell の形で書きます。式は 1 行で書けますし、`:{` から `:}` までの行や、括弧が閉じていない間・行の最後が `=` の間の続きの行を使えば、複数行にもできます (読み取りの規則は `cirka repl` と同じです)。`:load` するファイルには `module NAME where` のヘッダが要ります。
([../achc/01-hs-and-chs.md](../achc/01-hs-and-chs.md) の例と、[../02-quickstart.md](../02-quickstart.md) の「aCHC のコマンド」を見てください。)

### ネイティブとの違い

`--interp` と REPL の出力・終了コードは、ほとんどの場合ネイティブと同じです。使う前に知っておくとよい違いは次のとおりです。

- **動かせないもの**: スレッドの作成と待ち合わせ・イベントループ・`Std.Net`・`Std.Os` のシグナルとメモリに写したファイル・C のコールバック (`"wrapper"`)。
  使うと、そこで実行を終え、「`名前` cannot be called without a native build: …」という診断を出して終了コード 1 になります。ネイティブでビルドして動かしてください。
  このガイドの `native` の 3 つの例 ([05](05-effects-caps-sessions.md) と [例 04](../examples/04-effects-and-sessions.md) のセッション型・[06](06-ffi-and-interop.md) の `qsort`) がこれです。
  `MVar` の `take`・`read`・`put` と `Chan` の受信は動きます。待っても起こす相手がいない (スレッドがない) ので、待つ場面になると、ネイティブが何も起こせないときと同じに、`thread blocked indefinitely in an MVar operation` の `panic` で終わります。この場合は「native build」の診断にはなりません。
- **リークの報告**: ネイティブのデバッグ用ランタイムは、漏れたオブジェクトごとの行も出しますが、`--interp` は件数の 1 行 (`cirka: N objects leaked`) だけです。
  `panic`・`exit` で止まった場所のオブジェクトは、数えません。リリース用のランタイムの `cirka run` は何も報告しませんが、`--interp=safe` は報告します。
- **再帰の深さ**: 機械のフレームはネイティブより大きいので、同じ再帰でも、溢れる深さはネイティブより浅くなります (深さはモードとコンパイラのビルドでも変わります)。溢れると、
  それまでの出力を書いて、標準エラー出力に `stack overflow` を出し、終了コード 2 で終わります (ネイティブも同じです)。スタックの大きさは `CIRKA_STACK_SIZE` (`512m`・`2g` など) で決まります。`--interp` と REPL の既定は 1 GiB で、ネイティブのプログラムの既定は別です。
- **シグナル**: シグナルで終わったプログラムは、`128 + 番号` の終了コードで終わります (ネイティブの `run` もそうです)。ただしテストでは、ネイティブは `terminated by a signal` と報告しますが、
  `--interp` は `exit code 128+N` と報告します。
- **メモリの誤り**: 機械が見つけた誤りは、`cirka debug runtime: …` を標準エラー出力に書いて終了コード 3 で終わります。文言はネイティブのデバッグ用ランタイムとは違い、
  `fast` は解放後の使用を必ずは見つけません (`safe` で調べます)。
- **速さ**: ネイティブより遅いので、ベンチマークには使いません。
- **診断の `summary`**: `--error-format=json` の `summary` の行は、`run --interp` ではプログラム自身の標準エラー出力の後に出ます (ネイティブの `run` は前に出ます)。

違いの完全な一覧は、設計書の [01-architecture.md](../../design/01-architecture.md) の「ビルドなしの実行」にあります。

## 次の章

[../syntax/legacy-vs-v2.md](../syntax/legacy-vs-v2.md): v0.0.x の構文 (legacy) と v2 の対比と、移行の方法です。

---

[目次 (README)](../README.md) | 前: [06-ffi-and-interop.md](06-ffi-and-interop.md) | 次: [../syntax/legacy-vs-v2.md](../syntax/legacy-vs-v2.md)
