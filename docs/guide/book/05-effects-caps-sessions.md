# 能力・効果・セッション型

[目次 (README)](../README.md) | 前: [04-dependent-types-and-proofs.md](04-dependent-types-and-proofs.md) | 次: [06-ffi-and-interop.md](06-ffi-and-interop.md)

CirkaLang は、純粋な関数が副作用を起こせないようにします。副作用は、型に現れます。この章では、副作用を型で管理する 3 つの仕組みを学びます。

| 仕組み | 型に出るもの | 使いどころ |
|--------|-------------|-----------|
| 能力 (capability) | `Cap FileSystem` などの引数 | ファイル・ネットワーク・プロセス・時計・乱数・環境変数など、プログラムの外へ届く力を、引数として渡す |
| 効果 (effect) | `Eff es a` と、行 `es` の効果の並び | 状態・ログ・タイマーなどの操作を宣言し、ハンドラで解釈する |
| セッション型 | `Channel s` | 通信の手順 (送る・受ける・選ぶ) を型で表す |

## 1. 能力: `Cap k`

プログラムの外 (ファイルシステム・時計・乱数・環境変数など) に届く操作は、**能力の値**を引数に取ります。
能力は `main` (とテスト) だけが受け取り、`main` が必要な関数に渡します。**利用者は能力を作れません** (偽造できません)。
ただし、能力が保証するのは `extern` ブロックを書かないコードについてだけです。`extern "C"` で C の関数を直接宣言すれば、能力なしに外部に作用できます (信頼の境界は `extern` ブロックです。[06](06-ffi-and-interop.md))。
標準入出力・コマンドライン引数・自分のプロセスの情報 (`processId` など) には能力は要りません。

| 能力 | 種類 `k` |
|------|----------|
| ファイルシステム | `FileSystem` |
| 時計 | `Clock` |
| 乱数 | `Random` |
| 環境変数 | `Environment` |
| ネットワーク | `Network` (`Std.Net` の `listen`・`connect`・`resolve` など) |
| プロセスの起動 | `Process` (`Std.Process` の `spawn`・`run`・`output` など) |

- `main` の型は `IO ()` か、能力の引数を並べた `fn main(fs : Cap FileSystem, …) -> IO ()` です。
- 能力は普通の値で、レコードに入れたり、クロージャで捕らえたりできます。
- `erased` で受け取ると、実行時には何も渡されません (型の上だけの印になります)。
- 能力を使って作った動作 (`IO ()`) は、能力なしで渡せます。

```cirka
-- Capabilities (spec-v0.0.7.md §1): `main` receives them and passes them to
-- the functions that reach outside the program. They are ordinary values,
-- kept in records and captured by closures (threads: `cap_thread.cirka`).
module Main;

import Std.Fs as Fs;
import Std.Env as Env;
import Std.Time as T;
import Std.Random as R;
import Std.Process (processId);

-- Capabilities kept in a record (multiplicity ω: a constant at run time).
data World { MkWorld (Cap FileSystem) (Cap Clock); }

-- An erased capability: nothing is passed at run time.
fn roundTrip(erased fs : Cap FileSystem, path : String) -> IO Bool do {
  w <- Fs.writeFile fs path "abc";
  r <- Fs.readFile fs path;
  d <- Fs.removeFile fs path;
  pure
    (isOk w && isOk d && match r {
      Ok s => s == "abc";
      Err e => False;
    })
}

fn timed(x0 : World, path : String) -> IO Bool {
  match x0 {
    MkWorld fs clk => do {
      t0 <- T.monotonic clk;
      ok <- roundTrip fs path;
      t1 <- T.monotonic clk;
      pure (ok && t1 >= t0)
    };
  }
}

-- An action made with a capability is passed without it.
fn twice(act : IO ()) -> IO () do {
  act;
  act
}

-- Uniform numbers in a range (§1.4).
fn dice(erased r : Cap Random, n : Int) -> IO Bool {
  if (n == 0) {
    pure True
  } else do {
    x <- R.randomBelow r 6;
    if (x < 0 || x >= 6) { pure False } else { dice r (n - 1) }
  }
}

fn main(
  fs : Cap FileSystem,
  clk : Cap Clock,
  erased rnd : Cap Random,
  env : Cap Environment
) -> IO () do {
  pid <- processId;
  let path = "/tmp/cirka-capabilities-" ++ show pid ++ ".txt";
  ok <- timed (MkWorld fs clk) path;
  print ok;
  okDice <- dice rnd 1000;
  print okDice;
  a <- R.randomInt rnd;
  b <- R.randomInt rnd;
  print (a /= b);
  one <- R.randomBelow rnd 1;
  print one;
  p <- Env.getEnv env "PATH";
  print (isJust p);
  twice (Fs.appendFile fs path "x" >>= \r => print (isOk r));
  r <- Fs.readFile fs path;
  print r;
  d <- Fs.removeFile fs path;
  print (isOk d)
}
```

```output
True
True
True
0
True
True
True
Ok "xx"
True
```

能力を渡さずにファイルを読もうとしたり、種類が違う能力を渡したりすると、型の誤りです。

```cirka,fail=E1200
-- cap/no_cap.cirka in the v2 syntax (BUG-0122): the help of E1200 writes
-- the parameter and `main` as v2 does.
module Main;

import Std.Fs (readFile);

fn leak(path : String) -> IO () do {
  r <- readFile path;
  pure ()
}

fn wrongKind(erased clk : Cap Clock) -> IO () do {
  r <- readFile clk "/etc/hostname";
  pure ()
}

fn main(fs : Cap FileSystem) -> IO () { leak "/etc/hostname" }
```

関数の値の中に隠して能力を取り出すこともできません。実行時の関数を、消去される位置で使うと `E0507` です。

```cirka,fail=E0507
-- cap/forge_function.cirka in the v2 syntax (BUG-0122): the help of E0507
-- says `erased`.
module Main;

import Std.Fs (readFile);

fn viaFunction(f : () -> Cap FileSystem, path : String) -> IO () do {
  r <- readFile (f ()) path;
  pure ()
}

fn main() -> IO () { pure () }
```

## 2. 効果: `effect` と `Eff es a`

効果とセッション型は v0.1.0 では試作です (API は v0.0.7 のまま、今後変わりえます)。操作は末尾再開形だけで、操作の実装はその場で実行されて結果を返します。
途中で抜ける (例外のような) ハンドラや、何度も再開するハンドラは書けません。

`effect` で、操作の組を宣言します。操作を使う計算は `Eff es a` の型を持ち、`es` は使う効果の**行** (リスト) です。

- `Has Counter es` は、「行 `es` に `Counter` がある」という制約です。行に対して多相に書けます。
- 操作の引数の名前は**ラベル**で、型には入りません (`fn tick(by : Int) -> ()` の宣言は `fn tick(Int) -> ()` と同じです)。操作を呼ぶと `Eff es ()` の計算になり (`tick : [implicit es, Has Counter es] -> Int -> Eff es ()`)、ハンドラには `Int -> IO ()` の実装を渡します。
- ハンドラ (`handle`・`handleWith`) が、効果の操作を実際の処理に結びつけます。ハンドラを通すと、その効果は行から消えます。
- `runEff` は、すべての効果が処理された計算を `IO` で実行します。処理されていない効果が残っていると `E1262` です。
- 標準の効果が `Std.Effect` にあります (`State`・`Reader`・`Writer` など)。`runState`・`evalState`・`get`・`put`・`modify` などで使います。

次のプログラムは、`Counter` という効果を宣言し、その操作 `tick` を、状態 (`State Int`) で実装するハンドラ `counting` を書きます。

```cirka
module Main;

import Std.Effect;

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
  r <- runEff (runState 0 (counting (countdown 10)));
  printInt (snd r)
}
```

```output
55
```

- `countdown` は、行 `es` に `Counter` があればどんな行でも使えます (行の多相)。
- `counting` は、`Counter` を行の先頭から外し、残りの行の `State Int` で `tick` を実装します。`runIn cx` が、ハンドラの文脈の効果を使います。
- `runState 0 (…)` は、状態の初期値 0 で計算を実行し、(結果, 最後の状態) の組を返します。`snd r` が最後の状態、つまり 10 + 9 + … + 1 = 55 です。

処理されていない効果は、`runEff` で拒否されます。

```cirka,fail=E1262
-- An operation of an effect that is not in the row (spec-v0.0.7.md §2.3):
-- no handler is installed for it, and the signature does not ask for it.
module Main;

import Std.Effect;

effect Counter {
  fn tick(Int) -> ();
}

effect Log {
  fn say(String) -> ();
}

-- The signature has `Log` but not `Counter`.
fn noisy[implicit es : _, Has Log es]() -> Eff es () do {
  say "start";
  tick 1
}

-- `runEff` needs every effect handled.
fn main() -> IO () {
  runEff (do {
    say "hello";
    pure ()
  })
}
```

効果を使う処理は、本物のハンドラの代わりに**偽のハンドラ**を付ければ、必要な能力なしでテストできます ([07-testing-and-debugging.md](07-testing-and-debugging.md))。

## 3. セッション型: `Std.Session`

セッション型 (ここも試作です) は、2 つのスレッドが交わす通信の手順を型にします。

| 構築子 | 意味 |
|--------|------|
| `S.Send A s` | 値 `A` を送り、以降は `s` |
| `S.Recv A s` | 値 `A` を受け取り、以降は `s` |
| `S.Choose s t` | 自分が選ぶ (左 `s` か右 `t`) |
| `S.Offer s t` | 相手の選択を待つ |
| `S.Rec s`・`S.Var n` | 繰り返し (再帰) |
| `S.End` | 終わり |

- 通信路は `S.Channel session` の**線形な値**です。操作 (`S.send`・`S.recv`・`S.chooseLeft` など) のたびに、新しい通信路を受け取ります。
- 手順の型を外れた操作 (型違い・順序違い・早すぎる終了) は、型の誤りです (`E1200`)。
- 終わっていない通信路を使わずに捨てると `E0302`、同じ通信路を二度使うと `E0303` です。`End` になった通信路は、`close` しなくても捨てれば閉じます。複数の通信路をまたぐデッドロックは型では防げません。
- `S.connect client server` が、2 つのスレッドをつなぎ、通信路の両端を渡します。双対 (相手側) の手順が合っているかも、型で確かめられます。

次は、クライアントが足し算をサーバに頼み、やめるまで繰り返すプログラムです。

```cirka,native
-- Session types (spec-v0.0.7.md §3): a client asks a server for sums
-- until it quits. The protocol is a loop with a choice in it; the server
-- writes out the dual protocol, which is checked against `S.dual adder`.
import Std.Session as S;

-- The client's side.
fn adder() -> S.Session { S.Rec (S.Choose (S.Send Int (S.Send Int (S.Recv Int (S.Var 0)))) S.End) }

-- Asks for the sums of the pairs, then quits.
fn sums(x0 : List (Int, Int), lin c : S.Channel adder) -> IO Int {
  match x0 {
    [] => do {
      c <- S.chooseRight (S.enter c);
      S.close c;
      pure 0
    };
    (x, y) :: ps => do {
      c <- S.chooseLeft (S.enter c);
      c <- S.send c x;
      c <- S.send c y;
      (n, c) <- S.recv c;
      print n;
      r <- sums ps c;
      pure (n + r)
    };
  }
}

-- The server's side, written out.
fn server() -> S.Session { S.Rec (S.Offer (S.Recv Int (S.Recv Int (S.Send Int (S.Var 0)))) S.End) }

-- Answers until the client quits; the number of sums. The finished
-- session is dropped, which closes it.
fn serve(k : Int, lin c : S.Channel server) -> IO Int do {
  b <- S.offer (S.enter c);
  match b {
    S.Left c => do {
      (x, c) <- S.recv c;
      (y, c) <- S.recv c;
      c <- S.send c (x + y);
      serve (k + 1) c
    };
    S.Right c => pure k;
  }
}

fn main() -> IO () do {
  (t, k) <- S.connect (sums [(1, 2), (3, 4), (5, 6)]) (serve 0);
  print (t, k);
  (u, j) <- S.connect (sums []) (serve 0);
  print (u, j)
}
```

```output
3
7
11
(21, 3)
(0, 0)
```

`S.connect` は 2 つのスレッドを使うので、このプログラムは `cirka run --interp` では動かず、ネイティブで実行します
([07-testing-and-debugging.md](07-testing-and-debugging.md) の「インタプリタと REPL」)。

手順を外れた操作は、型の誤りで拒否されます。

```cirka,fail=E1200
-- A step out of the protocol is a type error (spec-v0.0.7.md §3.3): a
-- value of another type, an operation in the wrong order, ending early,
-- and the operation of the other endpoint.
module Main;

import Std.Session as S;

fn ask() -> S.Session { S.Send Int (S.Recv Bool S.End) }

fn wrongType(lin c : S.Channel ask) -> IO Bool do {
  c <- S.send c "three";
  (b, c) <- S.recv c;
  S.close c;
  pure b
}

fn wrongOrder(lin c : S.Channel ask) -> IO Bool do {
  (b, c) <- S.recv c;
  c <- S.send c 3;
  S.close c;
  pure b
}

fn early(lin c : S.Channel ask) -> IO () do {
  c <- S.send c 3;
  S.close c
}

fn offerInstead(lin c : S.Channel (S.Choose ask S.End)) -> IO () do {
  b <- S.offer c;
  match b {
    S.Left c => S.close c;
    S.Right c => S.close c;
  }
}

fn main() -> IO () { pure () }
```

## 次の章

[06-ffi-and-interop.md](06-ffi-and-interop.md): C のライブラリを呼び、C から CirkaLang の関数を呼びます。

---

[目次 (README)](../README.md) | 前: [04-dependent-types-and-proofs.md](04-dependent-types-and-proofs.md) | 次: [06-ffi-and-interop.md](06-ffi-and-interop.md)
