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
- [x] フロントエンドのモジュールのキャッシュ (プロセスの中の、結果をまるごと持つキャッシュまで。モジュールごとの再利用は FEAT-0312 に移した。ADR-213)
  - Prelude・`Std.*` などの標準ライブラリと、変わっていない依存モジュールの名前解決・推敲・Core / MIR の結果をキャッシュする
  - 1 つのファイルを編集した後の再実行を、2 回目以降は 100 ms 程度にする (小さいプログラムだけ届いた。下の P2A-I2 第 4 ラウンド)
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

### P2A-I2 第 1 ラウンド (計測を先に)

- 段階の時間: 既存の `--time-passes` を広げた (01-architecture.md §5)。aCHC のフロントエンドに `parse and rename`・`type inference`・`desugar to Core` を足し、
  CirkaLang の `totality and refinements` の中で Z3 を待った時間を `SMT solver (part of totality and refinements)` として出す (`cirka-smt` の `stats`)。
  プロセスの中で同じ時間を受け取れるように `pipeline::Options::timings` (`Timings`) を足した。`--time-passes` の出力の形は変えていない。
- 計測: `tests/bench.rs` の `edit_run` (`#[ignore]`、10-testing.md §5)。CI では `ci-filter: --release -- --ignored edit_run`。
- コードを読んで見込んだ費用の中心 (数字は CI の結果で確かめる):
  - フロントエンドはプログラム全体を毎回やり直す。1 行のプログラムでも、CirkaLang は Prelude (約 1,200 行) を、aCHC は Prelude から Cirka.Base (約 2,400 行) を
    構文解析・名前解決・推敲 (aCHC は型推論) する。`Std.*` (合わせて約 2,300 行) や mtl のモジュールを読むと、その分だけ増える。ここがいちばん重いと見込む。
  - `totality and refinements`: ライブラリの証明の責務は信頼するので検査しないが、検査する対象があると `Solver::from_env` が毎回 `z3 -version` のプロセスを 1 つ起こす。
    プログラムの責務の問い合わせはディスクのキャッシュ (`_build/<name>/verify/`) が 2 回目から答える。
  - `Core cleanups` が使わないライブラリのコードを落とすので、Core の最適化・MIR・Perceus・検証器・バイトコード変換は、使うコードの量に比例し、小さいと見込む。
  - ネイティブの `run` は LLVM (`-O2`) とリンクが大部分を占める。
- 第 2 ラウンド (キャッシュ) は CI の数字を見てから始める。

### P2A-I2 第 2 ラウンド (キャッシュ)

- 第 1 ラウンドの CI (run 51621178916) の数字 (同じプロセスの温まった回の中央値、ms): cirka-small 33.9・cirka-std 162.3・achc-small 235.6・achc-base 532.5。
  ネイティブの `run` は 146・350・398・914。重いのは推敲 (CirkaLang)・脱糖 (aCHC)・Core への変換と、整理の後の `Core optimizations` (cirka-std 49.0、achc-base 174.5)。
- キャッシュ: `cirka_driver::cache::FrontendCache` (01-architecture.md §5、ADR-213)。呼び出し側が持ち、成功したコンパイルの結果をまるごと持つ。
  読んだソースの中身かルートの下のソースの一覧が変われば全部をやり直す。鍵はオプション・フロントエンドのフラグ・作業ディレクトリ・検証器の環境変数。
  REPL と `--watch` (P2A-I3) は `FrontendCache::new(cirka::cache_spec())` を 1 つ持ち、`compile` を呼ぶだけでよい。
- モジュールごとの再利用はしていない: 両方のフロントエンドが段階ごとにプログラム全体を検査するので、変わっていないモジュールの結果を取り出すには
  推敲器と型検査器をモジュールごとの検査に作り直す必要がある (別のチケットの規模。ADR-213)。そのため、主ファイルを編集した後の温まった回は、
  このラウンドではキャッシュでは縮まない (編集なしの再実行だけが速くなる)。受け入れ条件の 100 ms 程度はまだ満たさない。
- 縮めた分 (ADR-214): リリースビルドでは、フロントエンドの Core 全体の Core Lint をやめ、`Core cleanups` の後の実行されうる部分だけを検査する
  (デバッグビルドは両方)。aCHC の `prims.core` はプロセスで 1 回だけ読む。
- `Core optimizations` がなぜ重いかを見るため、パスごとの時間を `Core opt: <パス>` として出す。次の CI の `edit_run` で、どのパスかを確かめる。
- ディスクのキャッシュの見積もり (ADR-213): まるごとの結果なら MIR のテキスト (印字器と読み込み器がある。`uncaught_hook` を足す) と警告の直列化で、
  プログラムあたり数百 KB・数百行の作業。ただし変わっていないプログラムの再実行にしか効かない。モジュールごとなら推敲済みの項・型付きの構文木の
  直列化が要り、モジュールごとの検査の後の作業になる。どちらも作らず、続きの作業とする。
- 試験: `tests/driver.rs` の `frontend_cache_cirkalang`・`frontend_cache_achc` (変わらなければ当たりで冷えた回と同じ MIR・出力・警告、主ファイル・
  import したモジュールの編集・新しいソースのファイル・`-O0`・フロントエンドのフラグはどれも外れで新しい結果、失敗は持たない、編集を戻すと最初と同じ)。
  `crates/cirka-driver/src/pipeline.rs` の単体テストは `Core opt:` を除いて段階の順を確かめる。

### P2A-I2 第 3 ラウンド (計測だけ)

- 第 2 ラウンドの CI: 全体の実行 run 51626546087 は全部通った。計測 run 51628655366 の温まった編集から実行まで (ms): cirka-small 30.0・cirka-std 157.7・
  achc-small 177.8・achc-base 486.7。キャッシュの当たりは 0.3〜1.5。ADR-214 で CirkaLang の Core への変換が約 35 %、aCHC の脱糖が約 40 % 縮んだ。
- 追加した計測 (10-testing.md §5): `interp_levels` (`-O0` と `-O2` の編集から実行までと VM での実行時間)、`frontend_profile` (callgrind の上位 25 関数)。
  CI では `ci-filter: --release -- --ignored interp_levels` と `ci-filter: --release -- --ignored frontend_profile`。動作は変えていない。

### P2A-I2 第 4 ラウンド (まとめ)

- 計測の推移 (温まった編集から実行まで、同じプロセス、中央値、ms。ネイティブの `run` は温まった回の壁時計):

  | プログラム | 第 1 ラウンド | 第 2 ラウンド | `-O0` (第 3) | キャッシュの当たり | ネイティブ |
  |---|---|---|---|---|---|
  | cirka-small | 33.9 | 30.0 | 29.1 | 0.3 | 146〜158 |
  | cirka-std | 162.3 | 157.7 | 105.4 | 0.7 | 350〜360 |
  | achc-small | 235.6 | 177.8 | 169.2 | 0.8 | 361〜398 |
  | achc-base | 532.5 | 486.7 | 313.0 | 1.5 | 878〜914 |

  run は第 1 ラウンド 51621178916、第 2 ラウンド 51628655366、第 3 ラウンド 51633142672。
- 最適化の段階 (ADR-215): 既定のまま (Core の最適化をすべて行う)。`-O0` は編集から実行までを最大で約 160 ms 縮めるが、VM での実行が 6.5〜94 倍遅い。
- プロファイル (第 3 ラウンド、callgrind): cirka-std は割り当てが自分のコストの約 42 %、achc-small は約 63 %。見つかった写しを局所的に除いた
  (同じ出力のまま。目標ごとに 1 コミット):
  - aCHC の脱糖: `match` ごとに局所変数の表 (プログラムのすべての束縛子で育つ) をまるごと写していたのを、元に戻す記録に替えた。
  - Core の単純化: 束縛ごとの式の写しを 1 回の巡回で 2 回から 1 回にした。
  - CirkaLang の Core への変換: case の選択肢ごとに文脈 (値・型・変数の列) をまるごと写していたのを、その場で広げて元に戻す形にした。
  - 効果は次の `edit_run` で確かめる (`ci-filter: --release -- --ignored edit_run`)。`frontend_profile` は `malloc` の呼び出し元も出す。
- 「温まった回で 100 ms 程度」の状態: cirka-small (30 ms) は届いた。cirka-std (約 158 ms)・achc-small (約 178 ms)・achc-base (約 487 ms) は
  届いていない (上の局所の修正の分を除く)。ライブラリの検査の分を除くにはモジュールごとの検査が要る (FEAT-0312 に提案を書いた)。
  achc-base は Core の最適化 (約 180 ms) も残る。
- 受け入れ条件の 2 つ目 (キャッシュが効いているときの `--interp` がネイティブよりずっと短いこと): 温まった回で 1.8〜5 倍短く、キャッシュの当たりでは
  1 ms 前後。判定は主セッションに任せる。
