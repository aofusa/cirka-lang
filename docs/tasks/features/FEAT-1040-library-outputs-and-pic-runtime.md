# FEAT-1040: ライブラリの出力 (`--emit=obj|staticlib|cdylib`)・PIC のランタイム・ランタイムの初期化と終了の C API

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-0047, FEAT-1026
- 設計: [07-backend.md](../../design/07-backend.md)・[05-runtime.md](../../design/05-runtime.md)・[08-ffi.md](../../design/08-ffi.md)

## 概要

今の `cirka` / `achc` は実行ファイルしか作れない。ランタイムも、実行ファイルにリンクする PIE の静的ライブラリしかない (ADR-120)。
C・Rust・Python などのプログラムから Cirka のコードを呼べるように、オブジェクト・静的ライブラリ・共有ライブラリを出力する。
あわせて、共有ライブラリに入れられる PIC のランタイムと、C の側から呼ぶランタイムの初期化と終了の API を足す。
Phase 2B (双方向 FFI) の最初の単位 (P2B-1) である。

## 作業内容

- [x] `--emit=obj|staticlib|cdylib` (`cirka`・`achc`)。出力の名前と `-o`、`--interp` との組み合わせの拒否
- [x] ライブラリの出力は PIC でコンパイルし、`cirka_main` を作らない。実行ファイルの経路の LLVM IR とリンクは変えない
- [x] PIC のランタイム (release と debug)。`main` を持たず、終了の処理でプロセスを終えない
- [x] スレッドローカルの領域を local-exec 以外の方法で読み、共有ライブラリでも動くようにする (静的なリンクは第 1b ラウンドの
  テストで確かめる。共有ライブラリの中のブロックは第 2 ラウンドの `library_host_threads_run_exports` で確かめる)
- [x] 参照カウント付きの `cirka_rt_init` / `cirka_rt_shutdown`。何度呼んでも安全で、リーク検査 (`CIRKA_LEAK_CHECK=1`) と合う
  (CI でリーク検査の陽性と陰性が通るまで)
- [x] 共有ライブラリが外に見せる記号を、ランタイムの API と書き出す関数だけにする (書き出す関数は第 2 ラウンド)
- [x] ホストのスレッドの終わりのフック: 終わったホストのスレッドのフリーリストをプールに、統計を合計に返す。`CIRKA_STATS` の報告は
  周回ごとにする (05-runtime.md §7.1、ADR-285。第 2 ラウンド)
- [x] MIR の書き出し (export): C の名前で呼べる関数と、その C の ABI の入口 (FEAT-0313 で実装)

## 受け入れ条件

- [x] Linux で `.so`・`.a`・`.o` を作れる。`nm -D` (`.so`) と `nm` (`.a`・`.o`) で期待する記号を確かめるテストが通る
- [x] C のプログラムから初期化と終了を繰り返し、別のスレッドからも呼ぶテストが通る。debug のランタイムのリーク検査で 0 件
- [x] 実行ファイル (`--emit=exe`) の LLVM IR が変わらず、実行の性能に退行がない (計測をこのチケットに記録する)
- [x] テストを追加し `scripts/ci.sh` が通る (CI の実行 51762623357: 全シャード、ced23ef1、ハーネス 2969/0/20。51767535716: lint・runtime・misc、48b8437c)

## メモ

- 2026-12-24 に Phase 2B の指示 (P2B-1) で起票した。
- 2026-12-24 第 1 ラウンド (P2B-1): `--emit=obj|staticlib|cdylib` (`build` だけ。`run`・`test`・`check` と `--runtime=tsan` は拒否)、
  コード生成のライブラリ様式 (`cirka_main` なし・`cirka_module_init`・`cirka_tls_addr`・hidden の記号)、ランタイムのライブラリ用の様式
  (`target/rt-pic`・`target/rt-pic-debug`、`--cfg cirka_lib`)、`cirka_rt_init` / `cirka_rt_shutdown` (`cirka_lib.h`)、`CIRKA_AR`・`CIRKA_NM` を足した。
  設計は ADR-236 (出力とランタイムの様式)・ADR-237 (ライブラリの TLS)・ADR-238 (初期化と終了)。テストは `tests/driver.rs` の
  `library_outputs_link_into_a_c_host` (CirkaLang と aCHC、release と debug、記号の検査、C のホストを 3 通りにリンクして 2 つのスレッドから
  初期化と終了を繰り返す、リーク 0) と各クレートの単体テスト。staticlib の数学関数の問題は BUG-0154 に分けた。受け入れ条件の確認
  (CI と性能の計測) と第 2 ラウンド (export) が残る。
- 2026-12-24 第 1b ラウンド: 第 1 ラウンドの CI (`interp_is_a_usage_error_outside_run` の文言だけが失敗) とレビューを受けて直した。
  - `--interp` の誤りの文言を固定するテスト (`achc`・`cirka` の `interp_cli.rs`) を新しい文言にした。
  - C のホストは、静的なリンク (`obj`・`staticlib`) で、init と shutdown の間に 2 つのスレッドでオブジェクトを作って解放し、
    `cirka_tls_addr` がスレッドの中で同じで、スレッドの間で違うことを確かめる。標準エラーが空であること (debug ではリーク検査も)、
    `CIRKA_STATS=1` で allocs が 0 より大きいこと、わざと残した 1 個を debug のリーク検査が報告することを確かめる。
    `cdylib` は init と shutdown だけ (ブロックは第 2 ラウンドで確かめる)。
  - 最後の shutdown は Cirka のスレッドを待たない。動いていれば、プールとリークの報告に触れずに 1 を返す。ランタイムが起動した
    スレッドからの shutdown は -2 を返す (`cirka_lib.h` の `CIRKA_RT_*`)。
  - `obj`・`staticlib` の `build` は、ホストのリンクに要る引数を注意として出す。`-lm` をオブジェクト・アーカイブの前にも置く (BUG-0154)。
  - ADR-236 の GOT の記述を直し、ライブラリの `tls()` の費用 (05-runtime.md §9.2) を書いた。
- 2026-12-24 第 1c ラウンド: 第 1b ラウンドの CI は成功した。追加のレビューを受けて直した。
  - `cirka_rt_init` も、ランタイムが起動したスレッドでは何もせず (数も変えず) -2 を返す。init と shutdown の組がそこで数を残さない。
  - ランタイムが起動したスレッドの見分けを、`stack_lo` ではなく TLS ブロックの `runtime_thread` (最後の欄) で行う。
  - `obj` の注意は `--runtime=debug` なら debug のランタイムを示す。C のホストは自分でも `floor` を呼ぶ (BUG-0154)。
    統計を求めない実行では `CIRKA_STATS` を環境から除く。
- 2026-12-25 第 2 ラウンド: ホストのスレッドの終わり・周回ごとの統計・共有ライブラリの TLS と記号を確かめ、残りの項目の根拠をまとめた。
  - ホストのスレッドの終わりのフック (ADR-285、05-runtime.md §7.1): ホストのスレッドは番号を付けるとき (init・shutdown・書き出した関数の
    入口、`tls::assign_id`) に、glibc の `__cxa_thread_atexit_impl(dtor, NULL, &__dso_handle)` でデストラクタを 1 度だけ登録する。
    デストラクタは `alloc::thread_exit` と `net::thread_exit` を呼ぶ。`pthread_key_create` ではなくこれにしたのは、登録が残っている間は
    glibc が `.so` のアンマップを遅らせ、`dlclose` の後にデストラクタがアンマップされたコードを指すことがないため。`__dso_handle` は
    どのリンクでも `crtbegin*.o` が hidden で定義するので、ふつうの extern で参照できる (CI でリンクを確かめる)。
    `cfg(all(cirka_lib, target_os = "linux"))` だけで、実行ファイルのランタイムのコードは変えていない。
    単体テスト `library::tests::a_host_threads_end_returns_its_lists_and_counts` (crates/cirka-runtime/src/library.rs:442)。
  - 周回ごとの統計: shutdown の報告は `alloc::take_stats` (合計と呼んだスレッドの数を取り出して 0 に戻す) にした。単体テスト
    `alloc::tests::take_stats_counts_since_the_last_take` (crates/cirka-runtime/src/alloc.rs:795)。
  - 共有ライブラリの TLS: `library_host_threads_run_exports` (tests/driver.rs:1752、`tests/driver/library/threads.cirka`・`threads_host.c`)。
    `cdylib` と `staticlib` を release と debug で作り、2 つのホストのスレッドが同時に書き出した関数を 1000 回ずつ呼ぶ (確保と解放、
    戻り値はブロックの中のスレッドの番号)。番号はスレッドの中で同じで、スレッドの間で違う。リーク検査は 0 件。`CIRKA_STATS=1` では、
    1 回目の報告が終わった 2 つのスレッドの確保を数え (2000 以上)、2 回目の周回 (主スレッドの 1 回の呼び出し) は自分の分だけを報告する
    (1 回目より少ない)。
  - 項目の根拠 (CI の番号は main session が記入する):
    - `.so`・`.a`・`.o` と `nm`: `library_outputs_link_into_a_c_host` (tests/driver.rs:1581。`.o` と `.a` の `nm` は 1629・1636 行、`.so` の `nm -D` の完全な集合は 1649 行)。CI run (main session)。
    - init と shutdown の繰り返しと 2 つのスレッド、リーク 0 (陰性) と、わざと残した 1 個の報告 (陽性、1727 行): 同じテスト。第 1b ラウンドの CI で成功。CI run (main session)。
    - 共有ライブラリの記号: 書き出しのない `cdylib` は `library_outputs_link_into_a_c_host` (1649 行)、書き出しのある `cdylib` は
      `exports_are_called_from_a_c_host` (tests/driver.rs:929、961 行) と `library_host_threads_run_exports` (1788 行) が、ランタイムの API と
      書き出す関数のちょうどの集合を確かめる。CI run (main session)。
    - MIR の書き出し: FEAT-0313 (`export "C" fn`・`--emit-header`・パニックの境界、abe88088 で統合)。
    - 実行ファイルの IR: CI の IR の検査。Phase 2B/2C の実行ファイルの IR は Phase 2A (main) と同じ (意図した macOS の変更の
      `tests/achc/run/h4/extern_nullable.chs` を除く)。計測は main session が記録する。
    - 実行ファイルの性能: この単位は実行ファイルのランタイムを変えていない (フックは `cirka_lib` だけ)。計測は main session が記録して印を付ける。
  - bless の要る期待出力はない。
- 2026-12-25 第 2 ラウンドの独立レビュー: 阻むものと大きな指摘はなし (フックの登録は 1 スレッド 1 度、ブロックはデストラクタの時点で有効、
  周回ごとの統計は引き算で負にならない、実行ファイルの様式は不変)。小と細を直した: デストラクタの最後に番号を 0 に戻し、後で走る
  デストラクタからの Cirka の呼び出しが再び登録する (`pthread_key` のデストラクタからの最初の呼び出しは対象外と書いた)。
  書き出した関数の入口は TLS ブロックを 1 度だけ引く (ライブラリでは `cirka_tls_addr` の呼び出しが 2 回だった)。
  05-runtime.md §7.1 と ADR-285 に、glibc 2.18 以降と C コンパイラのドライバでのリンク (`__dso_handle`) の前提、`dlclose` の実際の動き
  (登録の間はアンマップせず、後の `dlclose` か終了のときに外す)、動いているホストのスレッドの最大値の持ち越しを書いた。
- 2026-12-25 第 2 ラウンドのレビューの修正 (48b8437c) を CI の実行 51767535716 (lint・runtime・misc、`library_host_threads_run_exports` を含む) で確かめ、
  `feat/phase2bc` に統合した。残る受け入れ条件 (実行ファイルの LLVM IR と実行の性能) は、統合の枝の IR ゲートと `ci-bench` (FEAT-1046) で
  確かめて記録する。静的なアーカイブを Rust のホストにリンクできない問題は BUG-0195 で直す。
- 2026-12-25 統合のあと (feat/phase2bc 4e3f480c、Phase 2B/2C のすべての単位): 全体の実行 51787384315 (`ci-cross: windows-tests,macos-runtime`。
  ハーネス 2973/0/20、リークの検査ありで失敗 0、Windows と macOS のクロスビルドとその検査も成功)。IR のゲート 51792128328: 実行テストの
  実行ファイルの IR のハッシュ 795 行が基準と同じ (`IRHASH-TOTAL 407 6 8637f1e6aed51e2f`。基準は main 7e5b818 の IR から、macOS の 2a-4 回目で
  テストのソースを変えた `tests/achc/run/h4/extern_nullable.chs` の 2 行だけを入れ替えたもの)。速さ: `ci-bench` の実行 51787425485 (基準 main 7e5b818):
  時間の比の幾何平均 0.997 (最悪 1.029)、命令数の比の幾何平均 1.0015。印の `session.cirka` (命令数 1.046、時間 0.902) は測りの揺れで、
  退行ではない (FEAT-1046 のメモ、BUG-0205)。この間のランタイムの変更はライブラリの版 (`cirka_lib`) とテストだけで、実行ファイルのランタイムは同じ。
  受け入れ条件をすべて満たしたので完了とする。
