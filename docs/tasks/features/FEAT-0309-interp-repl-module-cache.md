# FEAT-0309: `cirka` / `achc` のビルドなしの実行 (`--interp`)・REPL・モジュールのキャッシュ

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-1035, FEAT-0307
- 設計: [01-architecture.md](../../design/01-architecture.md), [12-cirkalang.md](../../design/12-cirkalang.md)

## 概要

FEAT-1035 のバイトコード VM を `cirka` と `achc` から使い、ビルドせずにプログラムとテストを実行できるようにする。あわせて、標準
ライブラリと変わっていないモジュールの推敲の結果をキャッシュして、編集してから実行するまでの時間を短くし、対話的な REPL を用意する。

追加の要求 (Antigravity、2026-12-20) による。実装は Phase 1-4 (FEAT-0307) のレビューと main へのマージの後の Phase 2A で行う。

## 作業内容

- [x] CLI への統合
  - `cirka run --interp [--interp=fast|safe] <file|pkg> [-- args]`
  - `cirka test --interp [--filter=...] <file|pkg>` (コンパイルとリンクなしで、単体テストを繰り返し速く実行する)
  - `achc run --interp <file.hs|file.chs> [-- args]` (`.hs` と `.chs` の両方をビルドなしで実行する)
- [ ] フロントエンドのモジュールのキャッシュ
  - Prelude・`Std.*` などの標準ライブラリと、変わっていない依存モジュールの名前解決・推敲・Core / MIR の結果をキャッシュする
  - 1 つのファイルを編集した後の再実行を、2 回目以降は 100 ms 程度にする
- [ ] 対話的な REPL (`cirka repl` / `achc repl`)
  - 式をすぐに評価する。`fn` / `data` / `let` を順に定義していける
  - コマンド: `:type <expr>`・`:check`・`:verify` (Z3 で検証する)・`:load <file>`・`:reload`・`:stats` (確保数・リーク・ステップ数)・
    `:quit`
  - 診断はいつもどおり `cirka-diagnostics` で表示し、パニックしない
- [ ] ファイルの監視 (`cirka run --interp --watch` / `cirka test --interp --watch`。外部クレートを使わない軽いポーリングでよい)
  - 保存するたびに、検証と実行をやり直す

## 受け入れ条件

- [ ] `tests/cirkalang/run/` と `tests/achc/run/` の主なテストが、`--interp` でネイティブの実行と同じ結果を返す
- [ ] キャッシュが効いているときの `cirka run --interp` の編集から実行までの時間が、`cirka run` (LLVM でのビルド) よりずっと短いことを
  計測し (3 回以上の中央値)、このチケットに記録する
- [ ] `cirka repl` の対話のコマンド (`:type`・`:load`・`:reload`・`:stats`、定義の追加と評価のやり直し、不正な入力でパニックしないこと)
  の自動の統合テストが通る
- [ ] テストを追加し、`scripts/ci.sh` が Docker のコンテナの中で通る

## メモ

- 起票のときに気づいた点 (Phase 2A の設計で確かめる):
  - キャッシュの置き場所と、無効にする条件 (内容のハッシュ・コンパイラの版・オプション・構文のモード・契約のモード) を決める。
    環境に依存する値は `.env` に置く (AGENTS.md §4)。
  - REPL の入力は既定の構文 (v0.1.0 からは v2) で読む。legacy の構文をどう扱うかを決める。
  - `--interp` で実行するのも、ネイティブと同じく型と証明を消した後の MIR にする (証明は実行時の費用がない。AGENTS.md §1 の原則 5)。

### P2A-I1 (CLI への統合) の記録

- 設計は [01-architecture.md](../../design/01-architecture.md) §5「ビルドなしの実行」と ADR-210〜212 (`00-overview.md`)。VM との接続は 06-ir.md §2.7。
- `--interp[=fast|safe]` は `cirka-driver` の `parse_args` が受け取り (`cirka` と `achc` で共通)、`run` と `test` だけが持つ。`crates/cirka-driver/src/interp.rs` が
  `cirka_mir::execute` を `Io::Streamed` で呼ぶ。LLVM IR は `Options::skip_llvm` で作らない。
- `safe` は `cirka: N objects leaked` を常に、`fast` は `CIRKA_LEAK_CHECK=1` のときだけ報告する。インタプリタの経路で動かせないものは終了コード 1、機械の誤りは 101。
- 試験: `cirkalang_run`・aCHC の実行テストが各プログラムを `Fast` でも動かして比べる (`cirka_integration::check_vm_agrees`)。コマンドの試験は
  `crates/cirka/tests/interp_cli.rs` と `crates/achc/tests/interp_cli.rs`。受け入れ条件の最初の項目は CI の結果で確かめる。
- 残り: キャッシュと編集から実行までの時間 (P2A-I2)、REPL と `--watch` (P2A-I3)。

### P2A-I1 第 2 ラウンド (レビューの指摘)

- スタックの溢れ: 再帰が深すぎるプログラムがコンパイラのプロセスを落とした (終了コード 134、出力も失う) のを直した。`cirka-mir` が 1 GiB のスタックのうち
  64 MiB を残して使い切ると止まり (`Interp::check_stack`。`call_rets` と VM の `vm_call`)、`cirka` は出力を書き出して `stack overflow`・終了コード 2 で終わる。
- `execute_with` を足し (`execute` は同じものの `String` の版)、型のある誤り `RunError` (`Unsupported`・`Fault`・`StackOverflow`・`Internal`) とプログラムの名前
  (捕まえなかった誤りの前置きと `getProgName`) を渡せるようにした。文字列の前置きの比較をなくした。
- メモリの誤りはデバッグのランタイムと同じ `cirka debug runtime: …`・終了コード 3。`-l`・`-L`・`-Wl,`・`--runtime=`・`--unwind` は `--interp` で使い方の誤り。
  JSON の `summary` は実行の後。ほかに、リークの行の書き込みの失敗の無視、ストリームの実行のメモリの誤りの「stdout so far」の省略、用法の行の位置、
  `check_vm_agrees` の `leaked`・`orderly`、ビルドで何も作らないことの試験を直した。ネイティブとの残る違いは 01-architecture.md §5 に列挙した。

### P2A-I1 第 3 ラウンド

- 読み込めないライブラリは `RunError::Library` で終了コード 1 (名前を含む診断)。不正な MIR は `Internal` で 101。プログラムのメモリの誤りだけが `Fault` (3)。
- 実行のスレッドのスタックは `CIRKA_STACK_SIZE` (ネイティブと同じ読み方、既定 1 GiB)、止める位置は 64 MiB か 4 分の 1 の小さい方を残したところ。
  溢れの試験は `16M` で動かす (`execute_with_stack`)。`check_stack` は `cirka_diagnostics::stack` を使わない理由をコメントに書いた (呼び出しごとの費用と半分という予算)。
- ためる実行のメモリの誤りは、それまでの標準エラーも残す。リークするテストは手で書いた MIR で両方のモードの
  詳細を確かめた (ドライバの単体テスト)。ネイティブとの違いの一覧は 01-architecture.md §5 に全部書いた。

### P2A-I1 第 4 ラウンド

- 実行のスレッドを作れない (`CIRKA_STACK_SIZE` が大きすぎる) とき、パニックせず `RunError::Thread` の診断で終了コード 2。メモリの確保の失敗は `out of memory` で 2。
  内部の誤りは `internal compiler error:` の前置き。`execute` (試験のプロセス内の実行) は `CIRKA_STACK_SIZE` を読まず、既定の 1 GiB に固定した。
- 訂正: 前のラウンドの「ソースではリークするテストが作れない」は誤りだった。aCHC の `h3/cycles_warn.hs` はサイクルでリークし、CirkaLang も `MVar` のサイクルで
  リークするテストを書ける (`cirka test --interp` の試験を足した)。

### P2A-I3 (REPL と `--watch`)

- 設計は [01-architecture.md](../../design/01-architecture.md) §5「REPL」「ファイルの監視」と ADR-217〜219。共通のループ・コマンド・セッションは
  `crates/cirka-driver/src/repl.rs`、言語ごとの部分は `Language` を実装する `crates/cirka/src/repl.rs` と `crates/achc/src/repl.rs`。監視は `crates/cirka-driver/src/watch.rs`。
- セッションは入力をテキストで持ち、入力のたびに生成した 1 つのモジュールを全体でコンパイルする。フロントエンドを呼ぶのは `Session::compile` だけで、
  P2A-I2 のキャッシュはここに差し込む。定義の置き換えで検査を通らなくなった定義は取り除いて知らせる。式は探りの変数で型を得て、`IO` は実行、ほかは `print`、
  `Show` がなければ `<value> : T`。
- 未決事項 (legacy の構文): REPL の入力は v2 だけ。`:load` したファイルは自分の構文のまま読む (ADR-218)。
- `--watch` は `--interp` の `run`・`test` だけ。止める回数は `CIRKA_WATCH_RUNS` (`.env.sample`)。
- 試験: `crates/cirka/tests/repl_cli.rs` (定義・評価・置き換え・`:type`・`:load`/`:reload`・`:stats`・不正な入力・終わり・ブロックと `:check`・使い方の誤り)、
  `crates/achc/tests/repl_cli.rs`、`crates/cirka/tests/watch_cli.rs` (`run` と `test` の再実行・誤りの後も続くこと・使い方の誤り)、ドライバの単体テスト
  (入力の終わり・コマンドの解析・位置の対応・オプション・監視の回数と変更の検出)。作業内容の REPL と監視・受け入れ条件の 3 番目は CI が通ってから印を付ける。

### P2A-I3 第 2 ラウンド (レビューの指摘)

- 第 1 ラウンドは CI が通った (REPL の試験 cirka 11・achc 2、監視 4、ドライバの単体テスト)。独立のレビューの重大 1・軽微 11 などを直した。
- 重大: `test "…" { … }`・`tests { … }` の入力は検査されずに残り、後の `:check`・`:verify` を壊した。定義・import・`:load`・`:reload` はソースのテストも検査してから足す
  (`SourceTests::Check`。実行する式は今までどおり)。試験: 壊れた `test` は診断つきで拒否され、後の `:check` が通る。
- `panic = "abort"` なので `catch_unwind` は何も捕まえない。回復のコード (`catch_unwind`・`ice`・終了コード 101) を消し、ICE はパニックフックが報告してプロセスが終わると
  01-architecture.md §5 と ADR-217 に書いた。
- 待ちの上限: `cirka_testkit::run_with_stdin_timeout` (60 秒で殺して失敗) を REPL の試験と `watch_needs_interp` に使う。
- aCHC の入力の分類: `read "5" :: Int` のような式を宣言にしない (`::` の前が名前の並びだけのとき宣言)。中置の定義は演算子の名前で数える。
  `it`・`main` は両言語で定義を拒否する (メッセージと文書)。セッションの定義は読んだファイルと Prelude の同じ名前を隠す (`import … hiding (…)` を生成)。
- 1 つの入力が定義する名前は全部数え、重なる入力を入力ごと置き換える。置き換えでほかの名前が消えるときは `note`。
- `Show` のない値は探りの変数を強制してから `<value> : T` (aCHC は `seq`、CirkaLang は `-O0`)。
- 足りなかった試験: `Show` のない値、`:verify`・`:help`、`:reload` (読んだファイルなし・壊れた新しいテキスト)、`:load` が定義を捨てること、legacy のファイル、
  `FILE` の引数、JSON の診断、終わっていない入力。achc は `:check`・`:stats`・`:reload`・`let` の誤り・構文の誤り・中置の定義・隠すこと。
  `--watch` は読んだモジュール・JSON の区切り・パッケージのディレクトリ・`achc run --watch`。
- 低・nit: 監視は前の実行のファイルをフロントエンドの前に記録する (見つからなかったモジュールは見ない。文書に書いた)。`let x = e` の型が文字列として読めないときは入力への誤り。
  `--runtime=` など `build` のオプションは `repl` の使い方の誤り (2)。知らない `--NAME=VALUE` は `run` と同じくフロントエンドの誤り (1) のまま。
  USAGE と文書に `-O3`・`--release`・`--time-passes` を追加。試験の名前 `every_interp_mode_is_accepted`。

### P2A-I3 第 3 ラウンド

- 第 2 ラウンドの CI (run 51631013558) で cirka の `repl_cli` 2 件 (置き換えと `:reload` の位置) が落ちた。原因は `map_span`: CirkaLang の `wrap` が式の前に足す `(` から
  始まる範囲 (括弧つきの式の範囲) を、入力の区間が 1 バイト後から始まるため入力に戻せなかった。同じ行で入力の直前の生成テキストから始まり、入力に届く範囲は
  入力の先頭から始まる範囲に直す (複数の入力や、モジュール全体の範囲は戻さない)。単体テストを足した。aCHC の `it = (` も同じ形で、同じ関数で戻る。
- 生成する `main` が使うライブラリの名前を修飾した: CirkaLang は `Prelude.print`・`Prelude.pure` (リゾルバは修飾した `Prelude` を常に受け付ける)、aCHC は
  `import qualified Cirka.Base as ReplPrelude` (`Prelude` の import は暗黙の Prelude を無効にするので使わない)。`print` などを定義した後も、値は
  ライブラリの関数で表示される (両言語に試験)。
- aCHC の名前の数え方に、`data`・`newtype` のコンストラクタとフィールド、`class` のメソッド、GADT 形式のコンストラクタを足した (`hiding` に入る。`it`・`main` は拒否)。
- `cirka_testkit::run_with_stdin_timeout` は `try_wait` の誤りでも子を殺して待つ。文書: `:load`・`:reload` がテストの通らないファイルを拒むこと、
  置き換えが名前のない宣言 (`impl`・`instance`) も一緒に消すこと、`hiding` のモジュール名。
- 確認のレビュー (blocker・major 0) の低い指摘 3 件は主セッションが直した: 空白のないレコード (`P{px :: Int}`) のコンストラクタとフィールド、
  `data`・`class` の行の `--` の注釈 (Haskell と同じく `-->` などの演算子は注釈ではない)、GADT のレコード形式のコンストラクタ
  (`C :: { f :: Int } -> T`) のフィールド。単体テストを足した。
