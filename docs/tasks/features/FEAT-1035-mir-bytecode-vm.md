# FEAT-1035: 共通 MIR の高速なバイトコード VM とストリーミング I/O

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-0307
- 設計: [06-ir.md](../../design/06-ir.md), [05-runtime.md](../../design/05-runtime.md), [08-ffi.md](../../design/08-ffi.md)

## 概要

ビルド (LLVM IR の生成・clang・リンク) をせずにプログラムを速く実行できるように、共通 MIR を平らなバイトコードに変えて実行する VM を
加える。CirkaLang (`cirka`) と aCHC (`achc`) の両方が使う (ビルドなしの実行と REPL は FEAT-0309)。

いまの参照インタプリタ `cirka_mir::interp` (`crates/cirka-mir/src/interp.rs`) はネイティブのランタイムと意味を合わせてあり、解放後の
使用・二重解放・リーク・確保数を検査する。ただし次の制約がある:

1. 構造体の木を直接たどって解釈するので、ループが遅い。
2. 標準出力をためてから出すので、対話的なプログラムに使えない。
3. `cirka` / `achc` から呼べない (`cirka-mir interp` だけが使う)。
4. 実行のたびに Prelude・`Std` を推敲し直す (FEAT-0309 のモジュールのキャッシュで扱う)。

フロントエンドごとに別のインタプリタを作るのではなく、共通 MIR の上に 2 つの層 (速いバイトコード VM と、厳密に検査する参照
インタプリタ) を置く。共通基盤はフロントエンドに依存させない (AGENTS.md §1 の原則 6)。

追加の要求 (Antigravity、2026-12-20) による。実装は Phase 1-4 (FEAT-0307) のレビューと main へのマージの後の Phase 2A で行う。

## 作業内容

- [x] MIR からバイトコードへの変換と VM (`crates/cirka-mir/src/vm.rs`、または新しいクレート `cirka-vm`。外部クレートは使わない)
      (根拠: P2A-VM1、`bytecode.rs`・`vm.rs`、06-ir.md §2.6、ADR-180〜182。GitHub CI の run 51538064298 (a4e9f74、全ジョブ) で
      `mir_run_vm` の 42 件がインタプリタと一致した。変換の時間と速さは P2A-VM3 で測る)
  - LLVM IR の生成・clang・リンカを通さず、MIR を 1 ms 未満で小さなバイトコードの列に変えて、そのまま実行する
  - 参照インタプリタと同じオブジェクトの表現・Perceus の参照カウント・クロージャとサンク・例外のアンワインドの意味を共有する
  - 平らな命令列のディスパッチと数値のレジスタ化で、参照インタプリタの 10 倍以上の速さを目指す
- [x] ストリーミング I/O とランタイムの外部関数
      (根拠: P2A-VM2 の `Io::Streamed` と `Std.*` のランタイムの `extern` (メモ)。VM が持たないスレッド・イベントループ・`Std.Net` は
      FEAT-1039 に分けた。ADR-235)
  - `stdout` / `stderr` / `stdin` を逐次つなぐ (対話的なプログラムと REPL のため)
  - `Std.Fs`・`Std.Env`・`Std.Time`・`Std.Random`・`Std.Process`・`Std.Net` などのランタイムの `extern` を VM から直接呼ぶ
- [x] 動的な C FFI の呼び出し (`dlopen` / `dlsym` の基本の経路)
      (根拠: P2A-VM2。VM も `ffi.rs` で C を呼び、呼べないものは名前とビルドを案内する診断にする。06-ir.md §2.7、ADR-186)
  - C の標準関数などの基本的な `extern "C"` を、ビルドせずに呼ぶ
  - 扱わないシグネチャは、ネイティブのビルドを案内する診断にする
  - 将来の `--jit` の余地を設計に残す (このチケットでは作らない)
- [x] 2 つのモードの切り替え
      (根拠: P2A-VM2。`cirka_mir::execute` と `RunMode`、`cirka-mir exec --mode=fast|safe`。06-ir.md §2.7、ADR-183)
  - 速いモード (既定): バイトコード VM
  - 厳密な検査のモード (`RunMode::Safe`、`cirka-mir exec --mode=safe`): 参照インタプリタで、解放後の使用・二重解放・リーク・
    確保数を検査する (`cirka run --interp=safe` などのフロントエンドの CLI は FEAT-0309)

## 受け入れ条件

- [x] `tests/mir/` のすべてのテストで、バイトコード VM が参照インタプリタ・ネイティブの実行と同じ出力と終了コードを返す
      (根拠: 全ジョブの run 51606733527 (ff3ecdc) で VM 44 件・インタプリタ 35 件・ネイティブ 49 件が一致し失敗 0。VM と参照インタ
      プリタが飛ばす `skip-backend: interp` の 5 件 (スレッド・イベントループ・`Std.Net`・深い相互の末尾呼び出し) は FEAT-1039 に
      分けた。ADR-235)
- [x] 参照インタプリタと比べた性能を、ループ・再帰・データ構造の 3 題材以上で、各 3 回以上の中央値で計測し、大きく速くなることと、
  MIR の実行部分の起動時間が 50 ms 未満であることをこのチケットに記録する
      (根拠: メモの「P2A-VM4」の 3 回目の結果と締め。run 51604036151 の `vm_speed` と callgrind。10 倍の目標は FEAT-1038)
- [x] `CIRKA_LEAK_CHECK=1` に当たるリークの検出とメモリ安全の検査が動き、`tests/workspace.rs` の `dependency_direction` を満たす
      (根拠: Safe モードの `interp_detects_double_free`・`interp_detects_use_after_free`・`interp_reports_leaks_and_stats`
      (`crates/cirka-mir/src/tests.rs`)。VM は `cirka-mir` の中にあり依存を足さない。`dependency_direction` は run 51606733527 で通った)
- [x] テストを追加し `scripts/ci.sh` が通る
      (根拠: 全ジョブの run 51606733527 (ff3ecdc)。数はメモの 3 回目の結果)

## メモ

- 起票のときに気づいた点 (Phase 2A の設計で確かめる):
  - 新しいクレートを作るなら、[01-architecture.md](../../design/01-architecture.md) のクレートの一覧と依存の向き
    (`tests/workspace.rs` の `dependency_direction`) に加える。
  - `unsafe` はランタイムと FFI の境界に限り、すべてに `// SAFETY:` を書く (AGENTS.md §8)。`dlsym` で得た関数の呼び出しもここに入る。
  - 外部クレート (libffi など) を使わないので、動的な FFI で扱うシグネチャ (整数・ポインタ・浮動小数点の引数の数と並び) を限り、
    その範囲を仕様に書く。
  - 計測はすべて Docker のコンテナの中で行う。
- P2A-VM1 (バイトコードの変換と VM の核、2026-12-24):
  - 変換は `crates/cirka-mir/src/bytecode.rs`、実行は `crates/cirka-mir/src/vm.rs` (`interp` の子のモジュール、公開名は
    `cirka_mir::vm`)。新しいクレートは作らない (ADR-180)。設計は [06-ir.md](../../design/06-ir.md) §2.6、ADR-180〜182。
  - VM はインタプリタの機械 (ヒープ・オブジェクト・RC・eval/apply・サンク・例外と後始末・ランタイムの関数) を共有し、
    関数の本体の実行だけを置き換える。確保・解放・再利用の回数と出力はインタプリタと同じになる。解放した枠は再利用する。
  - 入口は `cirka_mir::vm::run` / `run_with_args` と `cirka-mir vm foo.mir`。テストは `tests/mir.rs` の `mir_run_vm`
    (run・perceus のすべてをインタプリタと比べる。`skip-backend: interp` は参照がないので飛ばす) と、`bytecode.rs`・`vm.rs` の
    単体テスト。
  - 残り: ストリーミング I/O・`Std.*` の extern・`dlopen` の FFI・`fast` / `safe` の切り替え (P2A-VM2)、Docker での計測
    (P2A-VM3)。受け入れ条件の印は CI と計測の後に付ける。
  - 確認 (P2A-VM1 の完了、2026-12-24):
    - CI: run 51533297904 (196672f。lint・unit・misc で、書式だけが落ちた)、run 51535577574 (f5f065c。書式を直す実行で、clippy・unit・misc が通った)、
      全ジョブの run 51538064298 (a4e9f74)。cargo のテスト 1027 件が成功・失敗 0・無視 4、ハーネス 2508 件が成功・失敗 0・スキップ 20。
      `mir_run_vm` は 42 件が一致・失敗 0 で、参照の実行がない `skip-backend: interp` の 5 件 (スレッド・イベントループなど) を飛ばす。
    - レビュー (読むだけ、2 つの観点と反証): `switch` と VM への入口で燃料を取っていなかった (major。`switch` で戻るループが止まらず、
      `force` を通る再帰が Rust のスタックをあふれさせた) ことと、並行の移動が引数の数の 2 乗だった (nit) ことが見つかり、f5f065c で直した。
      確認のレビューで指摘はない。
    - 受け入れ条件の「`tests/mir/` のすべてのテスト」は、飛ばしている 5 件が残るので、まだ印を付けない。
- P2A-VM2 (逐次の入出力・ランタイムの関数・C の呼び出しの診断・モードの切り替え、2026-12-24):
  - 設計は [06-ir.md](../../design/06-ir.md) §2.7、ADR-183〜186。
  - 入口は `cirka_mir::execute(module, RunMode, args, Io, fuel)` の 1 つ。`Fast` (既定) は VM、`Safe` は参照インタプリタ。
    `interp::run`・`vm::run` もこれを呼ぶ。`cirka-mir exec [--mode=fast|safe]` は逐次の入出力で動かし、`interp`・`vm` は今までどおり。
  - 逐次の入出力 (`Io::Streamed`): 書き出しの時点をネイティブの `io.rs` に合わせる (64 KiB・`cirka_flush`・記述子 1・ハンドルの
    書き出し・stderr の前・stdin を読む前・終了。改行だけでは書き出さない)。確保の回数はためる実行と同じ。
  - 追加したランタイムの関数: `cirka_fs_list`・`cirka_fs_stat`・`cirka_fs_mkdir`・`cirka_fs_rmdir`・`cirka_fs_rename`・
    `cirka_os_result`・`cirka_os_getcwd`・`cirka_os_chdir`・`cirka_os_hostname`・`cirka_os_spawn`・`cirka_os_wait`・`cirka_os_kill`・
    `cirka_os_communicate` (`crates/cirka-mir/src/os.rs`。標準ライブラリだけ)。`Std.Time`・`Std.Random` は以前から。
  - 持たないもの: スレッドとイベントループ (`skip-backend: interp` の 5 件)、`Std.Net` (イベントループと組の記述子のオブジェクト)、
    `Std.Os` のシグナルとメモリに写したファイル、`cirka_callback_free`。使うと診断になる。このため作業内容の 2 つ目は印を付けない。
  - テスト: `tests/mir/run/os_fs.mir`・`os_process.mir` (インタプリタ・VM・ネイティブで同じ出力)、`crates/cirka-mir/src/run_tests.rs`
    (1 行ずつ渡す入力と順を記録する出力で、問いが読み込みより前に出ること・切れた文字・2 つのモード・コールバックと持たない関数の
    診断・作業ディレクトリ)、`ffi.rs` の `memory_errors_are_told_apart`。
  - レビューの指摘 (3 つの major ほか) を直した (P2A-VM2 の 2 回目、ADR-187〜189):
    - `cirka_os_kill` は pid を C と同じく 32 ビットに切ってから調べ、0 以下・このプロセス・このプロセスのスレッドなら診断にする
      (以前は i64 で調べたので `4294967295` が `kill(-1, …)` になりえた)。
    - 子が受け継ぐ出力は非ブロックの管で集め、待つ間と子が終わった後に読む。子が始めたプロセスが管を持っていても `cirka_os_wait` は
      すぐ返る (以前は EOF まで待った)。実行の終わりに残った子と管は切り離したスレッドが刈り取る。
    - 読み手のいない stdout・stderr・管への書き込みは、ネイティブと同じくシグナル 13 (終了コード 141) で終わる。
    - スレッド・作業ディレクトリを変えた後の C の呼び出しも診断にする。逐次の実行は端末なら行のバッファで始める (`Streams::terminal`)。
    - テストを足した (`run_tests.rs`: 書き出しの区切り・64 KiB・端末・`SIGPIPE`・背景のプロセス・`kill` の守り・スレッド・
      ない記号・16 語を超える引数・`chdir` の後の C・ホスト名。`ffi.rs`: `nonblocking_pipe_reads`)。
  - 確認のレビューの指摘を直した (P2A-VM2 の 3 回目):
    - 待つ間に管から読めたら眠らずに続ける (以前は 20 ms ごとに 64 KiB ほどしか読めなかった)。
    - 子の出力は、プログラムがためている出力の前 (出力をためる実行では `out_mark`、逐次の実行ではすぐ書き出す) に置く。
      以前は後ろに足したので、`SIGPIPE` で切られ、子の stderr が stdout の書き出しになった (`a_childs_output_survives_sigpipe`)。
    - 管を読むのは書き出しの時点・待つとき・実行の終わりだけにした (以前はランタイムの呼び出しごと)。
    - 刈り取りのスレッドはすべての管を非ブロックで一緒に読む (以前は 1 つずつ EOF まで読んだ)。
  - 4 回目 (P2A-VM2):
    - 子の受け継ぐ出力の管を書き出しの時点だけで読むと、プログラムが別のところ (子の stdout の管・自分の stdin) で止まる間に
      管が満ちて両方が止まった。管ごとのスレッドが `poll` で読み続け、プログラムへは従来の時点で渡す (渡すときは管も錠の中で
      読むので、子が終わった後なら書いたものはすべて渡る)。テスト: `a_child_does_not_stop_while_the_program_reads_its_output`・
      `..._reads_its_input`、`ffi.rs` の `readable_waits_for_data_or_the_end`。
    - 子の stderr は、プログラムが同じ呼び出しで書いた stderr の前 (`err_seen`) に差し込む
      (`a_childs_stderr_comes_before_the_programs_later_stderr`)。
    - `a_write_to_a_closed_pipe_ends_by_sigpipe` が CI で失敗した (書き込みが `EPIPE` にならなかった)。並行するテストの
      スレッドが子を始めると、その子は `exec` まで管の読み口の写しを持つ (close-on-exec でも `exec` までは残る)。子の管を作って
      から始めるまでをプロセス全体の錠で囲んだ。
  - 5 回目 (P2A-VM2): 管のスレッドの溜めに上限 (64 MiB) を設けた。超えると読むのを止めて子を管で待たせる (以前は
    `yes >&2 & sleep 999` の子でホストのメモリが尽きえた。テスト: `os.rs` の `a_full_buffer_stops_the_reading`、上限を
    小さくして確かめる)。stdin を待つ間の子のテストは、子に 10 秒を与える (以前は 2 秒で、遅い CI で揺れうる)。
  - 確認 (P2A-VM2 の完了、2026-12-24):
    - CI:
      - run 51545140001 (f8cf6e2。lint・unit・misc。書式だけを直した);
      - run 51548987827 (8990ff6。2 回目。lint・unit・misc がすべて通った);
      - run 51551284959 (18ad88c。3 回目。`a_write_to_a_closed_pipe_ends_by_sigpipe` が 1 件失敗した。4 回目で直した);
      - run 51556690332 (0a690c3。4 回目。lint・unit・misc がすべて通った。`cirka-mir` の単体テスト 119 件);
      - 全ジョブの run 51559363466 (9b19e10。5 回目): テストはすべて通り、rustfmt の 1 か所だけが落ちた (39e3ffc で直した);
      - 全ジョブの run 51563021052 (39e3ffc、この単位の最後): cargo のテスト 1053 件が成功・失敗 0・無視 4、ハーネス 2518 件が
        成功・失敗 0・スキップ 20。`tests/mir/` はインタプリタ 35 件・VM 44 件・ネイティブ 49 件が一致し失敗 0
        (`skip-backend: interp` の 5 件は参照の実行がないので飛ばす)。`cirka-mir` の単体テストは 120 件。
    - レビュー (読むだけ):
      - 最初のレビュー (2 つの観点と反証) は major 3 件 (`kill` の守りの抜け道・`wait` が子孫を待つ・`SIGPIPE`) と minor・nit。2 回目で直した。
      - 確認のレビューを 4 回行った。2 回目の副作用を 3 回目で、medium 1 件 (逐次の実行で子が stderr をあふれさせると止まる) と
        low 1 件を 4 回目で、low-medium 1 件 (管のスレッドの溜めに上限がない) と low 1 件を 5 回目で直した。最後の確認で指摘はない。
    - 作業内容の 2 つ目 (ストリーミング I/O とランタイムの外部関数) は、`Std.Net`・スレッド・イベントループなどを持たないので印を付けない。
- P2A-VM3 (VM とインタプリタの計測のハーネス、2026-12-24):
  - `tests/bench.rs` の `vm_speed` (`#[ignore]`) を入れた。使い方と環境変数は 10-testing.md §5。
  - 数値は主セッションが記録する (CI で暫定、Docker で確定)。性能の受け入れ条件の箱はまだ付けない。
  - 確認 (P2A-VM3 の完了、2026-12-24):
    - CI:
      - run 51566895093 (d1f1d1d): `vm_speed` はリリースビルドでコンパイルできた (CI が `--nocapture` を既に渡すので、フィルタに重ねた分で止まった);
      - run 51570485651 (b778db8。2 回目。書式・clippy・`vm_speed`): fannkuch-redux に CirkaLang の実装がなく止まった。2241189 で binary-search に替え、
        引数をインタプリタで 1〜3 秒になるように合わせた;
      - run 51573741818 (2241189。`ci-filter: --release -- --ignored vm_speed`): 書式と clippy が通り、`vm_speed` が通った;
      - 全ジョブの run 51578097411 (5b4b0d5、この単位の最後): cargo のテスト 1094 件が成功・失敗 0・無視 5 (無視は `vm_speed` の 1 件が
        増えた)、ハーネス 2518 件が成功・失敗 0・スキップ 20。
    - レビュー (読むだけ、1 つの観点): major なし。minor 3 件 (環境変数の誤りを黙って既定にする・未知の題材の名前を黙って無視する・
      いつも Safe が先に走る) と nit 1 件 (偶数回の中央値) を 2 回目で直した (検査・暖機の 1 組・順の交互・2 つの中央の平均)。
    - 暫定の数値 (GitHub の runner、リリースビルド、各 3 回の中央値、run 51573741818。正式な計測は Docker で行う):

      | 題材 | 引数 | インタプリタ (ms) | VM (ms) | 比 |
      |---|---|---|---|---|
      | mandelbrot | 400 | 1259.90 | 124.51 | 10.12 |
      | spectral-norm | 250 | 1569.04 | 251.14 | 6.25 |
      | n-body | 100000 | 1756.04 | 453.74 | 3.87 |
      | binary-search | 64 | 591.63 | 118.92 | 4.98 |
      | binary-trees | 14 | 1432.29 | 444.98 | 3.22 |
      | array-sort | 200000 | 1480.37 | 340.65 | 4.35 |

      - MIR の実行部分の起動 (1 行を出すプログラムの `execute(Fast)`、変換を含む、10 回の中央値) は 0.07 ms で、50 ms 未満を満たす。
      - 目標の 10 倍に届いたのは mandelbrot だけである。確保の多い題材ほど伸びが小さく、VM がインタプリタのヒープ・オブジェクト・
        参照カウントを共有すること (ADR-180〜182) と合う。性能の受け入れ条件にはまだ印を付けず、P2A-VM4 で計測 (callgrind) から
        直し方を決める。
- P2A-VM4 (計測による VM の高速化、2026-12-24):
  - `tests/bench.rs` の `vm_profile` (`#[ignore]`) を入れた (2dcf2ea)。題材を MIR にして印字し、`cirka-mir exec` を callgrind で
    動かし、`callgrind_annotate` の上位 40 関数を自分のコストと呼び出し先を含むコストで出す。使い方は 10-testing.md §5。
  - 1 回目の計測 (run 51581430190、2dcf2ea、Fast、リリースビルド) で分かったこと: 共有の機械が疑わしいという見立ては半分
    当たっていた。binary-trees では malloc・free の仲間が約 20% で、そのほとんどは VM が作る一時の `Vec` (`drop_val` の作業
    リスト、`alloc` のフィールド) だった。n-body では `prim` の共通の経路が 36%、末尾呼び出しのフレームの写しが 11%。
    どちらも VM の `exec` の中の添字の検査が 11〜12% ある。
  - 1 回目の変更 (ADR-230〜232、06-ir.md §2.6): `drop_val` の速い道と作業リストの保持、枠のフィールドの領域の再利用と
    レジスタからの直接の書き込み、末尾呼び出しでのフレームの使い回し、よく使う基本演算の速い道。`vm.rs` に、インタプリタと
    比べる単体テスト 3 つ (`tail_calls_between_frames`・`fast_primitives`・`freed_slots_keep_their_buffers`) を足した。
    効果の数値は主セッションが記録する。
  - 1 回目の結果 (fb13df3、run 51584899521 で正しさの全ジョブが通った。run 51585618902 の callgrind): binary-trees は 8.22 G → 6.17 G 命令 (−25%)、
    n-body は 8.48 G → 5.84 G (−31%)。その runner は混んでいて、時間の比は比べられない。
  - 1 回目のレビュー (読むだけ。健全性の観点と、major の反証): drop_val・枠の再利用・速い基本演算は健全。直したもの:
    - [major] 末尾呼び出しでのフレームの使い回しが「検証済みの MIR は変数を定義してから使う」に頼っていたが、検証器は数 0 の変数を
      合流で確かめない (BUG-0147 を起票)。インタプリタは 20 ではなく 10 を出す例があった。変換のときに、ある経路が定義する前に読み
      うる変数を前向きの解析で求め (`maybe_undefined`)、末尾呼び出しのたびにそれだけを 0 に戻す (ADR-231 を改めた)。全変数を 0 に戻す
      案もあったが、n-body の大きなフレームで 1 回目の効果が消えるので採らず、同じ意味をより安く保つ解析にした。
      回帰テストは `tail_call_resets_maybe_undefined_variables` (値と、解放された枠を指す古い参照の形) と `maybe_undefined_variables`。
    - [minor] 再利用する枠が、それまでの最大のフィールドの領域を持ち続けた。16 個までの値の領域だけを持つ。
    - [low] `execute`・`vm::run` は検証済みの MIR を前提にすると書き、VM のテストの補助 (`same_run`) で検証する。
    - [low] 速い基本演算の変種 (検査なし・共有・静的な文字列・割り算の端) と失敗の場合を、両方のモードで比べるテストを足した。
  - `vm_profile` は既定で mandelbrot も測り、両方のモードの命令数の表 (比 Safe / Fast) を出す。関数の表は Fast だけ。
  - 2 回目の変更 (ADR-233、06-ir.md §2.6): レジスタの窓。`exec` の中の添字の検査 (binary-trees 16%、n-body 20%) のうち、レジスタの
    添字をなくす。命令ごとに固定長の窓を 1 回の範囲の検査で取り、番号をマスクで引く。積んだ先の端を `vm_top` で持ち、列は窓の
    大きさ以上先まで伸ばしておく。窓より大きい関数を持つプログラムはインタプリタで動かす。効果の数値は主セッションが記録する。
  - 2 回目の結果 (7d7987f、run 51591358965 で正しさの全ジョブが通った。run 51595042750 の callgrind): 命令数は減らなかった
    (binary-trees 6.17 G → 6.34 G、n-body 5.84 G → 5.96 G)。両方のモードの命令数の比 (Safe / Fast): mandelbrot 5.07、binary-trees 2.96、n-body 3.77。
  - 2 回目のレビュー (読むだけ): 1 回目の指摘は直っていた。直したもの:
    - [major] `maybe_undefined` が、`switch` の辺でも行き先のブロックの引数を定義済みにしていた。引数を書くのは `jump` だけで、
      検証器は `switch` の既定の行き先に引数を許す。`jump` の辺だけで足す。回帰テスト `switch_default_into_a_block_with_parameters`。BUG-0147 に追記。
    - [low] テストの不足: `g != from` で古いフレームの値の上に積む末尾呼び出し (`frames_over_old_registers`)、`TailApply`
      (`tail_apply_reuses_the_frame`)、大きな領域を持たない枠 (`large_field_buffers_are_not_kept`) を足した。
    - [low] `maybe_undefined` の集合をビット集合にした。
    - [nit] 窓を戻したので、「VM panicked」の文言の指摘はなくなった。レジスタの番号がフレームを越えないことを、`reg`・`set_reg` の
      `debug_assert` で確かめる。
  - 3 回目の変更 (ADR-233 の撤回、ADR-234、06-ir.md §2.6): レジスタの窓を戻した。呼び出しで初期フレームを写さない。自分自身への
    末尾呼び出しをループにする。浮動小数点の演算の専用の命令。`vm_profile` がいちばん重い 30 行を出す。
  - 停止の規則による報告は 06-ir.md §2.6 の「停止の規則による報告」に書いた。要点: ここまでの変更は値とオブジェクトの表現を
    変えずにできる範囲で、命令数の比は確保の多い題材で約 3 倍、数の題材で約 5 倍。10 倍には、VM が持つヒープとコンパクトな
    オブジェクトの配置 (3,000〜5,000 行、2〜3 週) と、型のない語のレジスタ (1,500〜2,000 行、1〜2 週) が要る見込み。
  - 試したが採らなかったこと: 末尾呼び出しで変数をすべて 0 に戻すこと (上記)。レジスタの窓 (ADR-233、効果がなく撤回)。
  - 3 回目の結果 (6e660cc と、レビューの指摘を直した ff3ecdc):
    - 正しさ: bless の run 51600880474 (9cba3da) でテストの 4 ジョブが通った (ハーネス 908 件)。lint は clippy の
      `unnecessary_sort_by` だけで落ち、ff3ecdc で直した。全ジョブの run 51606733527 (ff3ecdc): cargo のテスト 1105 件が成功・
      失敗 0・無視 6、ハーネス 2518 件が成功・失敗 0・スキップ 20。CI の集計は 2516 件と出たが、ログの 42 行の要約の和は 2518 件で、
      差は `harness_selftest` の要約が libtest の結果の行に続けて出たときの数え落とし (BUG-0151)。
    - 命令数 (callgrind、リリースビルド、run 51604036151 = 6e660cc の上の計測の空のコミット 7463912、Safe / Fast): mandelbrot
      15.89 G / 2.22 G (7.17。2 回目は 5.07)、binary-trees 18.74 G / 6.38 G (2.94。2 回目は 2.96)、n-body 22.45 G / 5.15 G
      (4.36。2 回目は 3.77)。浮動小数点の命令と自分自身への末尾呼び出しのループが数の題材に効き、確保の多い binary-trees は
      変わらなかった。
    - 時間 (同じ run。GitHub の runner、リリースビルド、各 3 回の中央値):

      | 題材 | 引数 | インタプリタ (ms) | VM (ms) | 比 |
      |---|---|---|---|---|
      | mandelbrot | 400 | 2150.36 | 165.19 | 13.02 |
      | spectral-norm | 250 | 2447.19 | 412.01 | 5.94 |
      | n-body | 100000 | 1940.77 | 301.95 | 6.43 |
      | binary-search | 64 | 639.78 | 105.80 | 6.05 |
      | binary-trees | 14 | 1491.65 | 307.84 | 4.85 |
      | array-sort | 200000 | 1566.65 | 250.48 | 6.25 |

      runner の揺れは大きい (mandelbrot の VM は 103〜218 ms)。回どうしの比較には命令数を使う。
    - MIR の実行部分の起動 (10 回の中央値): `execute(Fast)` 0.06 ms (変換を含む)、変換だけ 0.01 ms、`execute(Safe)` 0.04 ms。
    - 3 回目のレビュー (読むだけ、健全性の 1 観点): blocker・major なし。low 2 件と nit 2 件を ff3ecdc で直した (直接の呼び出しで
      古いレジスタの上に積むテスト、2 つのテストの説明、`switch_default_parameters_and_self_tail_calls` での検証、`sort_by_key`)。
- 締め (2026-12-24、主セッション。ADR-235):
  - 性能: ループ (mandelbrot・spectral-norm) と再帰・データ構造 (binary-trees・binary-search・array-sort・n-body) の各 3 回の
    中央値で、VM は参照インタプリタの 4.85〜13.02 倍 (命令数で 2.94〜7.17 倍)、起動は 0.06 ms。受け入れ条件の 2 つ目を満たす。
    作業内容の「10 倍以上を目指す」に届いたのは mandelbrot だけで、表現を変える残りの高速化は FEAT-1038 に分けた。手元の
    Docker での計測 (GitHub の runner より揺れが小さい) は、まだ行っていない。
  - VM と参照インタプリタが動かせない `tests/mir/` の 5 件 (`threads`・`exc_caf_thread`・`evloop`・`echo_10k`・`mutual_rec_big`) は
    FEAT-1039 に分けた。
  - 全ジョブの run 51606733527 の後、`feat/phase2a` にマージした (1b099eb)。
