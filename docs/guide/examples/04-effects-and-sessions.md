# 例 4: 効果とセッション型

[目次 (README)](../README.md) | 前: [03-verified-contracts.md](03-verified-contracts.md) | 次: [README](../README.md)

副作用を、効果とセッション型で型に出す例です。理論は [../book/05-effects-caps-sessions.md](../book/05-effects-caps-sessions.md) にあります。

## 能力から作る効果のハンドラと、偽のハンドラ

効果を、能力のインターフェースとして使います。本物のハンドラは `Cap FileSystem` から作り、効果を使うコードは能力を受け取りません。
偽のハンドラは、ファイルの代わりにメモリの上で動きます。

```cirka
-- An effect as the interface of a capability (spec-v0.0.7.md §2.6): the
-- real handler is made from `Cap FileSystem`, the code using the effect
-- receives no capability, and a fake handler runs it on files in memory.
module Main;

import Std.Effect;
import Std.Fs as Fs;
import Std.IO (IOError, MkIOError);
import Std.Process (processId);

effect Files {
  fn readText(String) -> Result IOError String;
  fn writeText(String, String) -> Result IOError ();
}

-- Copies a file, adding a mark; no capability is needed here.
fn copyMarked[implicit es : _, Has Files es](from : String, to : String) -> Eff es Bool do {
  r <- readText from;
  match r {
    Ok s => do {
      w <- writeText to (s ++ "!");
      pure (isOk w)
    };
    Err e => pure False;
  }
}

-- The real files, through the capability.
fn realFiles[implicit es : _, implicit a : Type](
  erased fs : Cap FileSystem,
  m : Eff (Files :: es) a
) -> Eff es a { handle (MkFiles (\p => Fs.readFile fs p) (\p, s => Fs.writeFile fs p s)) m }

-- Files in memory: a list of names and contents in the state.
fn lookupFile(p : String, x1 : List (String, String)) -> Result IOError String {
  match x1 {
    Nil => Err (MkIOError 2);
    (q, s) :: rest => if (p == q) { Ok s } else { lookupFile p rest };
  }
}

fn fakeFiles[implicit es : _, implicit a : Type, Has (State (List (String, String))) es](
  m : Eff (Files :: es) a
) -> Eff es a {
  handleWith
    (\cx =>
      MkFiles
        (\p => runIn cx (fmap (lookupFile p) get))
        (\p, s =>
          runIn cx (do {
            modify (\files => (p, s) :: files);
            pure (Ok ())
          })))
    m
}

fn main(fs : Cap FileSystem) -> IO () do {
  pid <- processId;
  let a = "/tmp/cirka-effect-files-" ++ show pid ++ ".txt";
  let b = a ++ ".out";
  w <- Fs.writeFile fs a "real";
  ok <- runEff (realFiles fs (copyMarked a b));
  r <- Fs.readFile fs b;
  d1 <- Fs.removeFile fs a;
  d2 <- Fs.removeFile fs b;
  print (isOk w && ok && isOk d1 && isOk d2);
  match r {
    Ok s => putStrLn s;
    Err e => print e;
  };
  -- The same code on the fake: the file system is not touched.
  r2 <- runEff (runState (("in", "fake") :: Nil) (fakeFiles (copyMarked "in" "out")));
  print r2;
  r3 <- runEff (runState Nil (fakeFiles (copyMarked "missing" "out")));
  print (fst r3)
}
```

```output
True
real!
(True, [("out", "fake!"), ("in", "fake")])
False
```

## 状態の効果とハンドラ

`Counter` という効果を、状態 (`State Int`) で実装するハンドラです。`countdown 10` が `tick` を 10・9・…・1 の引数で呼び、状態に足します。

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

## セッション型: 足し算のサーバ

クライアントが 2 つの数を送り、サーバが和を返す手順を、型 `S.Session` で書きます。手順を外れた操作は、型の誤りです。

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

`S.connect` は 2 つのスレッドを使うので、この例は `cirka run --interp` では動かず、ネイティブで実行します
([book/07-testing-and-debugging.md](../book/07-testing-and-debugging.md) の「インタプリタと REPL」)。

---

[目次 (README)](../README.md) | 前: [03-verified-contracts.md](03-verified-contracts.md) | 次: [README](../README.md)
