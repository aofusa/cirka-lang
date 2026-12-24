# 例 1: Hello World と CUI ツール

[目次 (README)](../README.md) | 前: [../achc/01-hs-and-chs.md](../achc/01-hs-and-chs.md) | 次: [02-borrowing-and-unique.md](02-borrowing-and-unique.md)

写してすぐに実行できる例です。どれも、ファイルに保存して `cirka run ファイル名` で動かします ([../02-quickstart.md](../02-quickstart.md))。

## Hello World

```cirka
module Main;

fn main() -> IO () do {
  putStrLn "Hello, CirkaLang!"
}
```

```output
Hello, CirkaLang!
```

## 引数・環境変数・時計

`main` が能力 (`Cap Environment`・`Cap Clock`) を受け取り、引数・環境変数・時刻を読みます。
`Env.args` はプログラムの引数 (`cirka run … -- a b` の `a b`) を返します。ここでは引数なしで実行します。

```cirka
-- Arguments, environment variables and clocks (spec-v0.0.2.md §8.3).
import Std.Env as Env;
import Std.Time as T;

fn main(env : Cap Environment, clk : Cap Clock) -> IO () do {
  as <- Env.args;
  print (Prelude.length as);
  v <- Env.getEnv env "CIRKA_TEST_SURELY_UNSET_VARIABLE";
  print v;
  p <- Env.getEnv env "PATH";
  print (isJust p);
  t0 <- T.monotonic clk;
  t1 <- T.monotonic clk;
  print (t1 >= t0);
  now <- T.now clk;
  -- After 2020-01-01.
  print (now > 1577836800000000000)
}
```

```output
0
Nothing
True
True
True
```

- 存在しない環境変数は `Nothing` になります。
- 時刻 `T.now` は、エポックからのナノ秒です。`T.monotonic` は、戻らない時計です。

## 終了コード

`exit n` が終了コードを決めます。`panic` は終了コード 1 で終わります。次のプログラムは、"before" を出力して、終了コード 3 で終わります。

```cirka,check
module Main;

fn stop() -> IO () { exit 3 }

fn main() -> IO () do {
  putStrLn "before";
  stop;
  putStrLn "after"
}
```

```sh
cirka run exit3.cirka; echo "exit code: $?"    # before / exit code: 3
```

## 標準入力を読む CUI ツール: `wc`

標準入力の行・単語・バイトの数を数えて、結果をファイルに書き、そのファイルを読み返して出力するツールです。
ファイルの操作には `Cap FileSystem` が要ります。入力が要るので、実行はせず検査だけにします。

```cirka,check
-- A small CUI tool (FEAT-0213): counts the lines, words and bytes of
-- standard input, writes the report to a file and prints the file.
import Data.String as S;
import Std.Fs as Fs;
import Std.IO as IO;
import Std.Process as P;

data Counts { MkCounts Int Int Int; }

fn count(s : String) -> Counts {
  let v = S.toStr s;
  MkCounts (S.foldLines (\n, l => n + 1) 0 v) (S.foldWords (\n, w => n + 1) 0 v) (S.length v)
}

fn report(x0 : Counts) -> String {
  match x0 {
    MkCounts l w b => S.intercalate " " [show l, show w, show b] ++ "\n";
  }
}

fn main(fs : Cap FileSystem) -> IO () do {
  input <- IO.getContents;
  match input {
    Err e => IO.ePutStrLn (show e);
    Ok s => do {
      pid <- P.processId;
      let path = "/tmp/cirka-tool-wc-" ++ show pid ++ ".txt";
      w <- Fs.writeFile fs path (report (count s));
      r <- Fs.readFile fs path;
      match r {
        Ok t => putStr t;
        Err e => print e;
      };
      d <- Fs.removeFile fs path;
      print (isOk w && isOk d)
    };
  }
}
```

```sh
printf 'the quick brown fox\njumps over\n\nthe lazy dog\n' | cirka run wc.cirka
```

```text
4 9 45
True
```

標準入力は `Std.IO.getContents` で読みます。失敗するかもしれない操作 (`Fs.writeFile`・`Fs.readFile`) は `Result` を返すので、`match` で `Ok` と `Err` を分けます。

---

[目次 (README)](../README.md) | 前: [../achc/01-hs-and-chs.md](../achc/01-hs-and-chs.md) | 次: [02-borrowing-and-unique.md](02-borrowing-and-unique.md)
