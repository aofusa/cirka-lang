# FEAT-1048: ランタイムのほかの同期の部分の単体テストを ThreadSanitizer で動かす

- 状態: done
- トラック: 共通基盤
- マイルストーン: P2
- 優先度: P2
- 依存: BUG-0322 (`scripts/ci.sh runtime-tsan`)
- 関連: BUG-0322
- 設計: [10-testing.md](../../design/10-testing.md)、[05-runtime.md](../../design/05-runtime.md) §9.7

## 概要

BUG-0322 で、`runtime` のジョブに `scripts/ci.sh runtime-tsan` を足した。`cirka-runtime` の単体テストのうち `main_thread::` だけを、
`-Zsanitizer=thread` と `-Zbuild-std` (std も計装する) で動かす。ほかの同期の部分の単体テストは、まだ ThreadSanitizer の下で動いていない。
`MVar`・チャネル・ほかの待ち (スレッド、イベントループの遠隔の投入、`blocking` など) の単体テストも、同じ段で動かす。
Phase 4 の条件ではない。

## 作業内容

- [x] `cirka-runtime` の単体テストのうち、スレッドをまたぐもの (`MVar`・チャネル・スレッド・イベントループの遠隔・`blocking` など) を洗い出す
- [x] それらを `runtime-tsan` の絞り込みに足す (テストの名前の前置きか、モジュールごとの複数の実行)。TSan で動かないもの (`fork` など) は理由を書いて外す
- [x] 報告が出たら、本物の競合はバグとして直し、偽の報告は理由を書いて抑える (出た 1 件はテストの読みの競合で、テストを直した。抑えたものはない)
- [x] `scripts/test-counts.py` の `[tsan]` の数え方と `--require-passed` が、足した実行でも働くことを確かめる

## 受け入れ条件

- [x] 洗い出した単体テストが `runtime` のジョブで ThreadSanitizer の下で通る (CI の run 52173195780: `[tsan]` 49 passed、報告 0 件)
- [x] 10-testing.md・05-runtime.md §9.7 に、TSan で動かす単体テストの範囲を書く
- [x] テストを追加し `scripts/ci.sh` が通る (lint と runtime は run 52173195780。全体は Phase 4 の batch 3b の全体の実行)

## メモ

- 2026-12-27: BUG-0322 の作業で起票した。std を計装しないと、std 自身の同期と `Arc` の fence に偽の競合が報告されるので、`-Zbuild-std` は外せない。
- 2026-12-27: `runtime-tsan` の絞り込みを 13 にした (1b6bb890。文書はその次のコミット)。洗い出したスレッドをまたぐ単体テスト:
  - `main_thread::` (11): 最初のスレッドで呼ぶ待ち行列と、同じ頼みの中で文字列を写す関数。
  - `evloop::` (17): 遠隔の投入 (`a_remote_posts_from_another_thread`)、`blocking` のスレッドプール (`blocking_work_runs_on_the_pool`)、
    受け口の数 (`the_inbox_counts_what_is_pending`)。残りは 1 つのスレッドのテストで、一緒に動く。
  - `tls::` (5): スレッドごとの TLS のブロックと errno。`library::` (7): 8 つのスレッドから同時の init と shutdown、ホストのスレッドの終わり。
  - `src/tests.rs` の 7 つ: `mvar_and_channel_between_threads`・`ping_pong_between_threads`・`shared_thunk_is_evaluated_once`・
    `shared_mutvar_compare_and_swap`・`spawn_and_join`・`every_thread_has_its_own_allocator_state`・`objects_freed_by_another_thread`。
  - `alloc::tests::take_stats_counts_since_the_last_take`、`dense::tests::the_detection_is_race_free`。
  - 外したもの: `os::` (fork した子でスレッドを動かす。TSan は子で何も検査せず、`die_after_fork` で子を終える)、
    `exception::tests::the_hook_gets_a_new_stack_deep_in_one` と `io::tests::stdin_characters`・`stdin_lines` (2 つ目のスレッドと何も共有しない)。
    callback・net・poller・region・cycles には、スレッドをまたぐテストがない。
  - 期待する `[tsan]` の数は 49 (無視 0)。`scripts/test-counts.py` は変えずに働く (1 つの二進に 1 つのキー)。
    絞り込みが 1 つでも何にも当たらなければ、段を失敗にする検査を足した。
  - コードを読んだ限り、本物の競合も、TSan に見えない happens-before による偽の報告もない
    (fence はなく、`--cfg cirka_tsan` では記述子の I/O が libc を通る)。注意: `alloc.rs` の `REGION_STATE` の `mode`・`base`・`size` は
    `init` が `HEAP_LOCK` の下で書き、`raw_alloc_slow`・`dealloc` が錠なしで読む。今のテストは `TEST_LOCK` で順序が付くが、
    `TEST_LOCK` を取らずに確保するテストを足すと、TSan が競合として報告しうる。
- 2026-12-27 CI の run 52165080926 (5f5fe946): TSan の段が `tests::mvar_and_channel_between_threads` でデータ競合を 1 件報告した
  (`halt_on_error=1` のため、報告までに通ったのは 35 本)。受け手が `(*v).rc` を普通の読みで読み、送り手がチャネルに送った後の
  `cirka_drop` (`dec_dies` の `fetch_add`) と並んだ。テストの読みの競合で、ランタイムは数を `object::rc` (原子的な読み) で読む。
  テストを `rc(v)` に直した。ほかの対象テストの普通の読みは順序が付く: `shared_thunk_is_evaluated_once` の値の数と `kind` は
  全スレッドの join の後、`spawn_and_join` の結果の数は、結果が MVar の錠の下で渡され、渡したスレッドがその後は結果に触れない。
- 2026-12-27 CI の run 52173195780 (41b59c27、lint と runtime): `[tsan]` は 49 passed、0 failed、0 ignored で、ThreadSanitizer の報告は 0 件。
  段の時間は 43.7 秒 (段の始まりから test result まで。うちビルド 43.38 秒、49 本の実行 0.30 秒)。最初の実行 (52165080926) は、
  上に書いたとおり、テストの読みの競合を 1 件見つけた。
