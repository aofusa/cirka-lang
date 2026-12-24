# FEAT-0309: `cirka` / `achc` のビルドなしの実行 (`--interp`)・REPL・モジュールのキャッシュ

- 状態: done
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
- [x] フロントエンドのキャッシュのうち、届けたもの
      (根拠: P2A-I2 第 1〜5 ラウンド。プロセスの中の、結果をまるごと持つキャッシュ `cirka_driver::cache::FrontendCache` (ADR-213)、
      段階ごとの時間 (`Options::timings`・`--time-passes`)、リリースビルドの Core Lint を整理の後の部分だけにすること (ADR-214))
- [ ] モジュールごとのキャッシュ (FEAT-0312 に移した。ADR-213)
  - Prelude・`Std.*` などの標準ライブラリと、変わっていない依存モジュールの名前解決・推敲・Core / MIR の結果をキャッシュする
  - 1 つのファイルを編集した後の再実行を、2 回目以降は 100 ms 程度にする (cirka-small だけ届いた。下の P2A-I2 第 4・第 5 ラウンド。
    残りはモジュールごとの検査が要るので FEAT-0312 に移した)
- [x] 対話的な REPL (`cirka repl` / `achc repl`)
  - 式をすぐに評価する。`fn` / `data` / `let` を順に定義していける
  - コマンド: `:type <expr>`・`:check`・`:verify` (Z3 で検証する)・`:load <file>`・`:reload`・`:stats` (確保数・リーク・ステップ数)・
    `:quit`
  - 診断はいつもどおり `cirka-diagnostics` で表示し、パニックしない
- [x] ファイルの監視 (`cirka run --interp --watch` / `cirka test --interp --watch`。外部クレートを使わない軽いポーリングでよい)
  - 保存するたびに、検証と実行をやり直す

## 受け入れ条件

- [x] `tests/cirkalang/run/` と `tests/achc/run/` の主なテストが、`--interp` でネイティブの実行と同じ結果を返す
      (根拠: 実行テストのハーネスが、各プログラムの参照インタプリタの実行の標準出力・終了コード・リークを、ネイティブと同じ期待の
      ファイルと比べ、VM (`Fast`) をそれに合わせる (`check_vm_agrees`)。全ジョブの run 51621116271 (37eacd8) の cirkalang-run と achc-run で
      通った。インタプリタで動かせないもの (スレッド・ネットワークなど) はネイティブのビルドを案内する)
- [x] キャッシュが効いているときの `cirka run --interp` の編集から実行までの時間が、`cirka run` (LLVM でのビルド) よりずっと短いことを
  計測し (3 回以上の中央値)、このチケットに記録する
      (根拠: 最終の統合の枝の計測 run 51653684805 (61d9106、`edit_run`、最初の実行の後の 5 回の編集の中央値)。`cirka run --interp` (温まった回) は
      41.8・189.4・155.6・428.5 ms で、ネイティブの `run` (温まった回、190.7・441.8・368.3・930.0 ms) より 2.2〜4.6 倍短い。同じプロセスで
      編集の後にコンパイルし直す形 (REPL・`--watch` の形) は 38.5・188.3・143.1・421.8 ms、変わっていないプログラムの再実行 (キャッシュの当たり) は
      0.4〜1.7 ms。読み方: 編集の後は、まるごとの結果のキャッシュは当たらないので、編集から実行までの差は LLVM とリンクを省く分。変わっていない
      モジュールを編集の後に使い回すキャッシュと「100 ms 程度」(作業内容。cirka-small だけ届いた) は FEAT-0312 に移した (ADR-213)。
      表と判定は下の「Phase 2A の統合と完了」)
- [x] `cirka repl` の対話のコマンド (`:type`・`:load`・`:reload`・`:stats`、定義の追加と評価のやり直し、不正な入力でパニックしないこと)
  の自動の統合テストが通る
      (根拠: `crates/cirka/tests/repl_cli.rs` の 21 件と `crates/achc/tests/repl_cli.rs` の 5 件 (CI の件数) が、各コマンドと定義の置き換え・評価・
      不正な入力の後も続くこと (`invalid_inputs_do_not_stop_the_loop`) を、60 秒で打ち切る子プロセスで確かめる。run 51634652988 (ede2316)・
      run 51636431505 (ee4ea29) で通った)
- [x] テストを追加し、`scripts/ci.sh` が Docker のコンテナの中で通る
      (根拠: 検証は Dockerfile のイメージの中で動く GitHub CI に移した (FEAT-1036。手元の Docker の `scripts/ci.sh` と件数が一致することを
      確かめてから切り替えた)。全単位を統合した run 51650186089 (61d9106) の全 13 ジョブが成功: cargo 1344 件成功・失敗 0・無視 9、
      ハーネス 2615/0/20、ガイド 97 ブロック)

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

### P2A-I1 の確認 (CI とレビュー、2026-12-24、主セッション)

- CI の記録:
  - run 51606283405 (0d1ec96、ラウンド 1。lint・unit・misc・cirkalang-run・achc-run): すべて成功。
  - run 51613026887 (a961a50、ラウンド 2。同じ範囲): すべて成功。cargo のテスト 993 件が成功・失敗 0・無視 4。
  - 全ジョブの run 51616631673 (ec672b5、ラウンド 3): 単体の 1 件 (`malformed_mir_is_an_internal_error`。MIR の構文解析が未知の関数を先に断る) だけが
    落ち、ラウンド 4 で直した。
  - 全ジョブの run 51621116271 (37eacd8、ラウンド 4): cargo のテスト 1248 件が成功・失敗 0・無視 6、ハーネス 2518 件が成功・失敗 0・スキップ 20。
  - run 51624964070 (1fda20e、この単位の最後。lint・unit・misc): すべて成功。C の文字列のメモリの不足は、ネイティブの `cirka_cstring_new` と同じ
    終了コード 251 (`malloc` がヌルを返したときも)。`cirka-mir exec` も `CIRKA_STACK_SIZE` を読む。
- レビュー: 4 回。1 回目 (Opus の意味論と Sonnet の試験、反証の検証) の major 1 (無限の再帰でコンパイラが落ちる) を 2 回目で直し、3 回目の blocker 1
  (OS が断るスタックの大きさでパニック) を 4 回目で直した。4 回目の確認 (Sonnet) の低い指摘 2 件は主セッションが 1fda20e で直した。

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
  achc-small 177.8・achc-base 486.7。キャッシュの当たりは 0.3〜1.5。ADR-214 で CirkaLang の Core への変換が約 35 %、aCHC の脱糖が約 40 % 縮んだ
  (温まった回の中央値、第 1 ラウンド run 51621178916 → 第 2 ラウンド run 51628655366、ms: `lower to Core` は cirka-small 13.7 → 8.4、
  cirka-std 38.7 → 25.1。`desugar to Core` は achc-small 158.2 → 89.0、achc-base 252.8 → 161.8)。cirka-std の合計が 4.6 ms しか縮まないのは、
  フロントエンドの合計 (103.4 → 94.1) の分から、新しい `Core lint (after cleanups)` (2.8) と `Core cleanups` の増えた分 (2.1 → 4.0) を引くため。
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

  run は第 1 ラウンド 51621178916、第 2 ラウンド 51628655366、`-O0` (第 3) は 51633142672 (`interp_levels`)。キャッシュの当たりとネイティブは
  第 2 ラウンドの run (ネイティブの幅は第 1・第 2 ラウンドの 2 つの値)。`-O0` の列は別の run なので、その run の `-O2` (cirka-small 30.2・cirka-std 157.6・
  achc-small 180.9・achc-base 474.8) と比べる。同じ `-O2` でも run の間で 1〜2 % 違う。
- 最適化の段階 (ADR-215): 既定のまま (Core の最適化をすべて行う)。`-O0` は編集から実行までを最大で約 160 ms 縮めるが、VM での実行が 6.5〜94 倍遅い。
- プロファイル (第 3 ラウンド、callgrind): cirka-std は割り当てが自分のコストの約 42 %、achc-small は約 63 %。見つかった写しを局所的に除いた
  (同じ出力のまま。目標ごとに 1 コミット):
  - aCHC の脱糖: `match` ごとに局所変数の表 (プログラムのすべての束縛子で育つ) をまるごと写していたのを、元に戻す記録に替えた。
  - Core の単純化: 束縛ごとの式の写しを 1 回の巡回で 2 回から 1 回にした。
  - CirkaLang の Core への変換: case の選択肢ごとに文脈 (値・型・変数の列) をまるごと写していたのを、その場で広げて元に戻す形にした。
  - 効果は次の `edit_run` で確かめる (`ci-filter: --release -- --ignored edit_run`)。`frontend_profile` は `malloc` の呼び出し元も出す
    (第 5 ラウンドで外した)。
- 「温まった回で 100 ms 程度」の状態: cirka-small (30 ms) は届いた。cirka-std (約 158 ms)・achc-small (約 178 ms)・achc-base (約 487 ms) は
  届いていない (上の局所の修正の分を除く)。ライブラリの検査の分を除くにはモジュールごとの検査が要る (FEAT-0312 に提案を書いた)。
  achc-base は Core の最適化 (約 180 ms) も残る。
- 受け入れ条件の 2 つ目 (キャッシュが効いているときの `--interp` がネイティブよりずっと短いこと): 温まった回で 1.8〜5 倍短く、キャッシュの当たりでは
  1 ms 前後。判定は主セッションに任せる。

### P2A-I2 第 5 ラウンド (レビューの指摘と仕上げ)

- 第 4 ラウンドの CI: 全体の run 51637774094 (f8b8eec) は clippy を含めて全部通った (cargo 1252 通過・0 失敗・9 無視、ハーネス 2518 通過・0 失敗・20 飛ばし)。
  計測の run 51638629285 (`edit_run`・`frontend_profile`) も通った。
- この run の機械は第 2 ラウンドより約 12 % 遅い (どの変更も触れない段階が 11〜28 %、ネイティブの `run` が 12〜14 % 長い)。そのため、callgrind の命令数と、
  その揺れと比べた段階ごとの差で判断した:
  - aCHC の脱糖の元に戻す記録 (75c7416): 残す。achc-small の命令数 1,738,304,070 → 1,053,757,446 (-39.4 %。`_int_malloc` -61 %、`malloc_consolidate` -67 %)。
    遅い機械でも脱糖は -60 % (achc-small)・-70 % (achc-base)、編集から実行までは 177.8 → 134.6 ms・486.7 → 394.2 ms。
  - 単純化の 1 巡ごとの写しを 1 回に (db37f6a): 残す。cirka-std の命令数は cirka-std の 2 つの修正を合わせて 1,264,141,144 → 1,227,112,002 (-2.9 %)。
    機械の揺れと比べると `Core opt: simplifier` と `Core optimizations` が cirka-std で約 8〜9 %、achc-base で約 5 % 速い。
  - CirkaLang の Core への変換で文脈をその場で広げる形 (3793473): 戻した (`git revert`)。`lower to Core` は cirka-std で 12.7 % 増え、触れていない段階
    (構文解析 12.6 %、推敲 10.6 %) と同じだけで、得が測れない。戻したので、`expr` が文脈を元のまま返すという検査のない前提もなくなった。
  - `frontend_profile` の `malloc` の呼び出し元は、すぐ上の枠 (`__rdl_alloc`) しか出ず役に立たないので外した。
- 新しい数字 (この run、温まった編集から実行まで、同じプロセス、中央値、ms。機械が約 12 % 遅いことに注意):

  | プログラム | 温まった回 | キャッシュの当たり | ネイティブの `run` (温まった回) | 比 |
  |---|---|---|---|---|
  | cirka-small | 32.7 | 0.3 | 180.5 | 4.9 倍 |
  | cirka-std | 168.9 | 0.8 | 404.6 | 2.3 倍 |
  | achc-small | 134.6 | 0.9 | 341.8 | 2.4 倍 |
  | achc-base | 394.2 | 1.6 | 844.9 | 2.1 倍 |

- 第 1 回の独立レビュー (blocker・major なし) の指摘を直した:
  - キャッシュ (ADR-213、01-architecture.md §5): 呼び出し側のソースの表は外れでも置き換える (1 つの表を持ち続けても、編集の後にまた当たり、表が育たない)。
    読んだソースが記録した名前で開けないとき・主ファイルかルートのパスが UTF-8 でないときは持たない。一覧はモジュール名の形のディレクトリと
    `<モジュール名>.<拡張子>` のファイルだけで、ディレクトリの項目をすべて数えて 20,000 で打ち切る。各ファイルの大きさ・更新時刻・モード・inode も比べ、
    読めなかったファイルが読めるようになれば外れにする。ソルバーのパスと大きさ・更新時刻も鍵に入れる。鍵は `Options` を `..` なしで分解する。
    持つのは 8 つまで。
  - ADR-214 の判断を `pipeline::frontend_lints(debug_assertions)` にまとめ、両方の値を単体テストで確かめる (動作は同じ)。
  - ADR-215 の理由を計った範囲だけに直した (`-O0` で 1〜162 ms 縮む、6 つの VM のプログラムは 6.5〜94 倍遅い、そのため既定のまま)。
  - aCHC の脱糖の記録は、`split_off` の代わりに `drain` で戻す (閉じるたびの確保がなくなる)。
  - `edit_run`: 要約は中央値と書き、同じプロセスの最初の回を「first」と呼ぶ (2 つ目のプログラムからは冷えていない)。ランタイムがビルドできなければ
    `--interp` だけを計り、理由を書く (失敗にしない)。計測の試験は、成功したプログラムの作業ディレクトリと callgrind の出力を消す。
- 試験: `cirka_driver::cache` の単体テスト (鍵が作業ディレクトリ・主ファイル・検証器の環境変数・ソルバー・各オプションと 2 つの組み合わせで変わり、
  外したフィールドでは変わらない。UTF-8 の判断。記録した名前で開けないソース。モジュール名。一覧 (ロックファイル・`node_modules`・`_build` を除く、
  項目の上限、モードの変化)。持ち続けるソースの表。8 つの上限)、`pipeline` の単体テスト (ADR-214 の両方の値と、整理の直後の Lint)、
  `tests/driver.rs` の `frontend_cache_*` に、警告のある当たり・持ち続けるソースの表・ライブラリのモジュールを隠すファイル・消した import・
  2 つのオプションの変更・失敗が古い結果を捨てることと失敗を持たないことの区別を足した。作業ディレクトリと環境変数は、同じプロセスの
  ほかの試験と競合するので、統合テストでは変えず単体テストで確かめる。
- 第 5 ラウンドの CI (run 51643931963) は clippy の 2 件 (`cloned_ref_to_slice_refs`、`cache.rs` の単体テスト) だけで止まった (build は成功)。
  確認のレビュー (Opus、blocker・major 0) の指摘とあわせて主セッションが直した: 一覧を読めないディレクトリはディレクトリ自身の印で記録し
  (読む権限がなくても探せるので、ローダは中のモジュールを開ける)、ないルートは `None` で記録する (単体テスト
  `unlistable_directories_and_missing_roots`)。ソルバーは `Solver::from_env` と同じく `CIRKA_Z3` を `env::var` で読み、`PATH` では実行できる
  最初のファイルを選ぶ。`edit_case` は失敗したケースの作業ディレクトリを残す。ADR-213 と 01-architecture.md のソルバーの記述をそろえた。

### P2A-I2 の確認 (CI とレビュー、2026-12-24、主セッション)

- CI の記録:
  - 計測: run 51621178916 (第 1 ラウンド)、run 51628655366 (第 2)、run 51633142672 (第 3、`interp_levels`・`frontend_profile`)、run 51638629285 (第 4)。
  - 全ジョブ: run 51626546087 (7ba72f5、第 2) と run 51637774094 (f8b8eec、第 4) はすべて成功。run 51643931963 (f0df211、第 5) は clippy の 2 件で
    止まり、主セッションの修正の run 51646902977 (2ceba71) で全 13 ジョブが成功した (cargo 1262/0/9、ハーネス 2518/0/20)。
- レビュー: 2 回。1 回目 (キャッシュ・試験と文書・写しの除去の 3 つの観点) は blocker・major 0 で、minor と low を第 5 ラウンドで直した。
  2 回目の確認 (Opus) は前回の指摘がすべて直ったことを確かめた (blocker・major 0)。その low 1 件 (一覧を読めないディレクトリ) と nit は
  主セッションが 2ceba71 で直した。残した nit は 2 つ: `key()` が実際の値を渡すことの試験がない (試すのは `key_text`。`key()` は 3 行)、
  編集のときにルートを 2 回歩く (速さだけ)。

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

### P2A-I3 の確認 (CI とレビュー、2026-12-24、主セッション)

- CI の記録:
  - run 51626109772 (7c0fd1f、ラウンド 1。lint・unit・misc・cirkalang-run・achc-run): 最初のコンパイルですべて成功。
  - run 51631013558 (96dc4fa、ラウンド 2。lint・unit・misc): cirka の `repl_cli` 20 件中 2 件 (式の誤りの位置) だけが落ちた。ラウンド 1 からあった
    `map_span` の誤りで、ラウンド 3 で直した。
  - run 51634652988 (ede2316、ラウンド 3。同じ範囲): すべて成功。
  - run 51636431505 (ee4ea29、主セッションの修正。lint・unit): すべて成功。
- レビュー: 3 回。1 回目 (Opus の正しさと Sonnet の試験・文書、反証の検証) の major 1 (検査されない `test` のブロックが残る) と minor 11 を
  2 回目で直した。2 回目と 3 回目の確認 (Sonnet) は blocker・major 0。3 回目の低い指摘 3 件 (空白のないレコード・`--` の注釈・GADT の
  レコードのフィールド) は主セッションが ee4ea29 で直した。
- 統合: 最初の統合 (14cbf9c) は、worktree の HEAD が 96dc4fa で外れていた (後のコミットが枝に載らなかった) ため、ラウンド 2 までしか
  入っていなかった。2 回目の統合でラウンド 3 と ee4ea29 を入れた。
- 統合の CI: run 51640844659 (14cbf9c) は、ラウンド 3 で直した位置の試験 2 件だけ失敗した。run 51644384228 (b4b5ccd、全 13 ジョブ):
  すべて成功。cargo 1322 件成功・失敗 0・無視 6、ハーネス 2610/0/20、ガイド 92 ブロック。

### Phase 2A の統合と完了 (2026-12-24、主セッション)

- 統合: I1 (8192f3f)、I3 (14cbf9c と b4b5ccd)、I2 (61d9106) を `feat/phase2a` にマージした。I2 のマージで衝突したのは、I3 が REPL のために
  分けた `compile_renamed` (achc) と、I2 の段階の時間。分けた形のまま時間を付けた。ほかの衝突は ADR の表・01-architecture.md §5・このメモ。
- 統合の CI: run 51644384228 (b4b5ccd)、run 51649330440 (c3fdae1、ガイドの統合の後)、run 51650186089 (61d9106、全単位) は、どれも全 13 ジョブが成功した。
  最後のもの: cargo 1344 件成功・失敗 0・無視 9、ハーネス 2615/0/20、ガイド 97 ブロック。
- 最終の計測 run 51653684805 (61d9106、release、`edit_run` と `frontend_profile`。編集は最初の実行の後に 5 回、中央値、ms):

  | プログラム | 同じプロセス (温まった回) | キャッシュの当たり | `run --interp` (温まった回) | ネイティブの `run` (温まった回) | 比 |
  |---|---|---|---|---|---|
  | cirka-small | 38.5 | 0.4 | 41.8 | 190.7 | 4.6 倍 |
  | cirka-std | 188.3 | 0.8 | 189.4 | 441.8 | 2.3 倍 |
  | achc-small | 143.1 | 1.0 | 155.6 | 368.3 | 2.4 倍 |
  | achc-base | 421.8 | 1.7 | 428.5 | 930.0 | 2.2 倍 |

  比は、ネイティブの `run` を `run --interp` で割ったもの (どちらも温まった回)。
- この機械は第 4 ラウンドの run の機械より遅い: 変更が触れない段階 (構文解析だけの再計測 +8〜17 %、Perceus、Core の最適化) とネイティブの `run`
  (+6〜10 %) が、同じくらい長い。callgrind の命令数は機械によらず、cirka-std 1,227,112,002 → 1,233,911,812 (+0.55 %。3793473 を戻した分)、
  achc-small 1,053,757,446 → 1,053,900,206 (+0.01 %) で、退行はない。比は第 4 ラウンド (4.9・2.3・2.4・2.1 倍) とほぼ同じ。
- 受け入れ条件 2 の判定 (主セッション): 満たす。編集から実行までは LLVM のビルドより 2.2〜4.6 倍短く、変わっていないプログラムの再実行は 2 ms 未満。
  ただし編集の後に効くのは LLVM とリンクを省く分で、キャッシュはまるごとの結果だけ。変わっていないモジュールを使い回す形と「100 ms 程度」は
  FEAT-0312 (ADR-213)。この読み方は Phase 2A の報告で最終の判定に回した。
- 状態: 作業内容のうち届けたものと受け入れ条件の 4 つがそろったので done にした。モジュールごとのキャッシュは FEAT-0312 (todo)。
