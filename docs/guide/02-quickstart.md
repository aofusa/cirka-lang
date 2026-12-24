# すぐに始める

[目次 (README)](README.md) | 前: [01-overview.md](01-overview.md) | 次: [book/01-basics.md](book/01-basics.md)

この章では、環境を作り、Hello World を動かし、`cirka` と `achc` の主なコマンドを一通り使います。

## 1. 環境 (Docker)

ビルドとテストは、Ubuntu 24.04 の Docker コンテナの中で行います (対象は x86_64 Linux だけです)。コンテナには LLVM・Rust・Z3・valgrind などが入っています。
環境に依存する値 (ツールのパスや版など) はすべてリポジトリ直下の `.env` に置きます。

```sh
cp .env.sample .env            # 初回のみ。CIRKA_UID / CIRKA_GID を `id -u` / `id -g` に合わせる
docker compose build           # イメージを作る
docker compose run --rm dev    # コンテナの中のシェル
```

コンテナの中で、コンパイラをビルドします。

```sh
cargo build                    # target/debug/cirka と target/debug/achc ができる
scripts/build-runtime.sh       # ランタイム (libcirka_rt.a) を作る。`cirka run`・`build`・`test` (と `achc run`・`build`) の前に 1 度必要 (ほかの場所に置いたら CIRKA_RUNTIME_DIR で指す)
```

以降の例では、`cirka` と書いた所は `target/debug/cirka` (リリース版なら `target/release/cirka`) のことです。パスを通しておくと楽です。

```sh
export PATH="$PWD/target/debug:$PATH"
cirka --version                # `CirkaLang v…` の形で版を出す
```

## 2. Hello World

`hello.cirka` を作ります。1 ファイルが 1 つのモジュールで、入力ファイルのモジュール名は `Main` です。入口は `main` で、型は `IO ()` です。

```cirka
module Main;

fn main() -> IO () do {
  putStrLn "Hello, CirkaLang!"
}
```

```output
Hello, CirkaLang!
```

```sh
cirka run hello.cirka          # コンパイルして実行する
```

- `fn main() -> IO () do { … }` の `do { … }` は、動作 (`IO`) を順に並べるブロックです。文は `;` で区切ります。
- 字下げは意味を持ちません。`{ … }` と `;` が構造を決めます。

## 3. `cirka` のコマンド

```sh
cirka run hello.cirka                # コンパイルして実行する
cirka run hello.cirka -- a b         # `--` の後ろはプログラムの引数
cirka build hello.cirka -o hello     # 実行ファイルを作る (-O0 -O1 -O2 / --release)
cirka check hello.cirka              # 検査だけ (型・所有権・全域性・証明)。コードは作らない
cirka test hello.cirka               # ソースの中の test を実行する (book/07)
cirka run --interp hello.cirka       # ビルドなしで実行する (VM)。--interp=safe は参照インタプリタ
cirka test --interp hello.cirka      # ビルドなしで test を実行する
cirka run --interp --watch hello.cirka   # 保存するたびに検査して実行し直す
cirka repl                           # 対話的に定義を足し、式を評価する
cirka fmt hello.cirka                # v2 の正準の形に整形する
cirka lint hello.cirka               # 警告 (使わない import・変数など)
```

| コマンド | 内容 |
|----------|------|
| `cirka run` | コンパイルして実行します。終了コードはプログラムのものです |
| `cirka build` | 実行ファイルを作ります (`-o` で名前を決めます)。`--emit=llvm` で LLVM IR を出します |
| `cirka check` | 実行しないで、型・所有権・全域性・証明 (Z3) の検査をします。ソースの中の `test` も検査します |
| `cirka test` | `test "名前" { … }` の宣言を、テストごとに別のプロセスで実行します (`tests { … }` の中の宣言はテストのビルドにだけあります。`--filter=S` で名前に `S` を含むものだけ) |
| `cirka run --interp` | 実行ファイルを作らずに実行します (LLVM IR を作らず、リンクもしません)。`--interp` は `--interp=fast` (バイトコードの VM) と同じで、`--interp=safe` は参照インタプリタです。`safe` は解放後の使用・二重解放を調べ、リークを必ず報告します。`build`・`check`・`-o`・`--emit=llvm`・`-l`・`-L`・`-Wl,`・`--runtime=`・`--unwind` とは組めません |
| `cirka test --interp` | `test` を、テストごとのプロセスを作らずに同じ機械で実行します。報告と終了コードは `cirka test` と同じです |
| `--watch` (`run`・`test` の `--interp` と) | ソースのファイルが変わるたびに、検査と実行をやり直します。誤りがあっても止まらず、Ctrl-C で終わります |
| `cirka repl` | 標準入力から定義・式・コマンド (`:type`・`:load` など) を読んで評価します。v2 の構文だけを読みます。`[FILE]` を渡すと最初に `:load` します |
| `cirka fmt` | 整形します。`--check` は書き換えずに差があるファイルを挙げ、`--stdout` は結果を標準出力に出します。`--to-v2` は legacy を v2 に変えます ([syntax/legacy-vs-v2.md](syntax/legacy-vs-v2.md)) |
| `cirka lint` | 警告を出します。`--fix` で安全な修正だけを書き込みます。FILES はファイルかディレクトリです |
| `cirka bindgen` | C のヘッダから `extern` の宣言を作ります ([book/06](book/06-ffi-and-interop.md)) |
| `cirka lsp` | エディタ向けの Language Server (LSP) を標準入出力で動かします (`--stdio`) |

主なオプション (`run`・`build`・`check`・`test` で共通):

| オプション | 内容 |
|------------|------|
| `-O0` `-O1` `-O2` / `--release` | 最適化の水準 (`--release` は `-O2`) |
| `--runtime=release\|debug` | ランタイムの種類。`debug` は検査とリークの報告つき |
| `--error-format=human\|json` | 診断を文章で (既定) か、標準エラー出力の JSON の行で出す |
| `--syntax=legacy\|v2` | 構文の指定 (`cirka.toml` の `syntax` より優先。既定は v2) |
| `--contracts=verify\|check\|off` | 契約と洗練型の扱い ([book/04](book/04-dependent-types-and-proofs.md)) |
| `--dump=rn,tt` | 名前解決後の形と、推敲した TT を出す (共通の段は `core`・`mir`・`llvm` など) |
| `--time-passes` | 各段階の時間を出す |

編集して実行するだけなら、`--interp` が早道です。ネイティブの実行ファイルを作る手間 (LLVM とリンク) がなく、保存するたびに `--watch` で実行し直せます。
式を 1 つずつ試すなら `cirka repl` です。出力はネイティブと同じですが、スレッド・イベントループ・`Std.Net`・C のコールバックは動かせず、
再帰の深さの上限・リークの報告・シグナルで終わったときの扱いが少し違います (ほかの違いと詳細は [book/07-testing-and-debugging.md](book/07-testing-and-debugging.md) の「インタプリタと REPL」、
設計は [01-architecture.md](../design/01-architecture.md) の「ビルドなしの実行」)。

## 4. 誤りを見る

`cirka check` は、実行する前に誤りを見つけます。診断には、コード (`E1200` など)・ソースの位置・案内がつきます。
次のプログラムは、`Int` を返す式を `Bool` として返しているので拒否されます。

```cirka,fail=E1200
module Main;

fn f(x : Int) -> Bool { x + 1 }

fn main() -> IO () { pure () }
```

コンパイラは、利用者の誤りで異常終了しません。誤りは必ず診断で報告します。

## 5. パッケージ (`cirka.toml`)

複数のモジュールからなるプログラムは、パッケージにします。ディレクトリか `cirka.toml` を `cirka run`・`build`・`check`・`test` に渡します。

```text
hello/
├── cirka.toml
└── src/
    ├── Main.cirka        # 入口 (module Main)
    └── Strings.cirka     # module Strings
```

```toml
[package]
name = "hello"
version = "0.1.0"
edition = "0.1.0"
syntax = "v2"                  # 省略すると v2。v0.0.x の構文のソースは "legacy"

[dependencies]
util = { path = "../util" }
```

- `name` と `edition` は必須です。`edition` は `"0.1.0"` と完全に一致しなければなりません。
- `src/Main.cirka` がないパッケージはライブラリです。`check` と `test` は使えますが、`build` と `run` はできません。
- `import` できるのは、自分のパッケージ・`[dependencies]` に書いたパッケージ・付属のライブラリだけです。
- 依存するパッケージのモジュールは、そのパッケージ名のパスカルケースの名前空間の下に置きます (`util` の `src/Util/Strings.cirka` は `Util.Strings`)。自分のパッケージのモジュールには名前空間がありません。

```sh
cirka run hello/               # パッケージを実行する
cirka check hello/cirka.toml   # cirka.toml を渡してもよい
```

## 6. aCHC のコマンド

aCHC は、Haskell のプログラムを GC なしで動かします。`achc` のコマンドは `build`・`run`・`check` (と `bindgen`) で、`-O`・`--runtime`・`--emit`・`--error-format` などの共通のオプションを取ります (aCHC には `--ownership=`・`--cycles=` もあります)。

```sh
achc run Main.hs               # コンパイルして実行する
achc check Main.hs             # 型と所有権の検査だけ
achc build Main.hs -o main     # 実行ファイルを作る
achc run --interp Main.hs      # ビルドなしで実行する (--interp=safe もある)
achc run --interp --watch Main.hs   # 保存するたびに検査して実行し直す
achc repl                      # 対話的に宣言を足し、式を評価する
```

```hs
main :: IO ()
main = putStrLn "Hello from aCHC"
```

```output
Hello from aCHC
```

- `.hs` は Haskell モード、`.chs` は Cirka モードです ([achc/01-hs-and-chs.md](achc/01-hs-and-chs.md))。
- パッケージは `achc.toml` で指定します (`[package]` の `name`・`main`・`source-dirs`、`[compiler]` の `ownership` など)。
- 所有権の診断の水準は `--ownership=off|warn|strict` で選びます (既定は `warn`)。
- `achc run --interp`・`--watch`・`achc repl` は `cirka` と同じ働きです ([book/07-testing-and-debugging.md](book/07-testing-and-debugging.md) の「インタプリタと REPL」)。
  `achc test` は使えません (Haskell のソースの `test` は未対応と診断されます)。そのため `achc` では、`--interp` と `--watch` を `run` だけに付けます。`achc repl` では、`:verify` は使えません。

`achc repl` の会話の例です (`>` の行が入力、それ以外は出力です。このページの記録も doctest が検査します)。

```achc-repl
> double x = x * 2
> double 21
42
> data T = A | B deriving Show
> B
B
> putStrLn "hi"
hi
```

## 7. 次に読むもの

- 言語を順に学ぶ: [book/01-basics.md](book/01-basics.md)
- 写して動かせる例: [examples/01-hello-and-cli.md](examples/01-hello-and-cli.md)
- 早見表: [syntax/ai-cheatsheet.md](syntax/ai-cheatsheet.md)

---

[目次 (README)](README.md) | 前: [01-overview.md](01-overview.md) | 次: [book/01-basics.md](book/01-basics.md)
