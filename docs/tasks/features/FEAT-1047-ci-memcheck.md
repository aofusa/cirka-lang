# FEAT-1047: CI で、ネイティブのプログラムを memcheck にかけ、ケースを絞る (`ci-memcheck`・`ci-cases`)

- 状態: done
- トラック: 共通基盤
- マイルストーン: P4 (Phase 4)
- 優先度: P1
- 依存: FEAT-1036 (GitHub の CI)、FEAT-1046 (制御行の作り方)
- 設計: [10-testing.md](../../design/10-testing.md) §6.5

## 概要

AGENTS.md §7 は、実行テストのネイティブのプログラムが `CIRKA_ALLOC=system` の valgrind (memcheck) でエラー 0 であることを求める。
今は `scripts/memcheck.sh` (ローカルの Docker) だけが動かす。ローカルの Docker の実行は止まり、検証は GitHub の CI に移っているが、CI には memcheck の実行がない。
TLS の単位 (P4-3b) の実行テストと Phase 4 の節目の確認に必要になった。

制御行を 2 つ足す。

- `ci-memcheck: 1`: 統合テストのジョブを `scripts/memcheck.sh` と同じ設定 (`CIRKA_ALLOC=system`・`CIRKA_VALGRIND=1`・ケースの時間切れ 10 倍) で動かす
- `ci-cases: <部分文字列>`: ハーネスのケースの絞り込み `CIRKA_TEST_FILTER`

## 作業内容

- [x] `scripts/ci-plan.py`: `ci-memcheck`・`ci-cases`、`ci-mode: bless`・`ci-bench`・`ci-bootstrap-measure` との組み合わせの拒否、`matrix` の `valgrind`・`cases`、ジョブの時間切れの 10 倍 (上限 360 分)、出力 `memcheck`・`cases`・`case_timeout`
- [x] `.github/workflows/ci.yml`: テストのジョブの環境変数 (動かさないときは空)、`Counts` の禁止リストの追加、先頭の説明
- [x] `scripts/ci-docker.sh`: 4 つの変数をコンテナに渡す (空なら渡さない)
- [x] valgrind の報告を失敗の成果物 `valgrind.txt` にも残す (`tests/lib.rs`)
- [x] テスト (`tests/cross_build.rs`): 計画の出力・拒否・ワークフローの配線
- [x] 設計書 (10-testing.md §6.5・メモリの行)
- [x] 何も走らなかった実行を通さない: `ci-cases` でケース 0 件、memcheck で valgrind を通った実行が 0 (`scripts/test-counts.py --require-cases/--require-valgrind`、ハーネスの `memcheck:` の行)
- [x] valgrind を通らなかったケースを理由付きで 1 行ずつ出す (`memcheck: left out`)
- [x] CI で動かし (例: `ci-memcheck: 1`、`ci-cases: net_tls_`、`ci-shards: cirkalang-run`)、メモに結果を記録する

## 受け入れ条件

- [x] 制御行がなければ、計画の出力とジョブの構成は変わらない (テスト `a_run_without_ci_memcheck_and_ci_cases_is_unchanged`)
- [x] `ci-memcheck: 1` は統合テストのジョブだけに変数と 10 倍の時間切れを付け、拒否する組み合わせを拒む (テスト `ci_memcheck_marks_the_integration_shards_and_scales_the_timeouts`・`ci_memcheck_is_refused_with_bless_and_the_speed_jobs`)
- [x] `ci-cases` は完全な実行を終わらせる (テスト `ci_cases_sets_the_case_filter_and_ends_the_full_run`)
- [x] `-- memcheck: skip` のテストは `Counts` を失敗させず、apps の `memcheck skipped` の規則は変わらない (スキップの行を出さない。テスト `the_workflow_passes_memcheck_to_the_programs`)
- [x] valgrind が失敗にしたケースの報告が、ログと失敗の成果物に残る
- [x] ケースが 0 件の実行と、valgrind を通った実行が 0 の memcheck の実行は失敗する (テスト `test_counts_fails_a_run_with_no_cases_or_no_valgrind_runs`)
- [x] CI の実行で、memcheck のジョブが動き、エラー 0 で終わる
- [x] テストを追加し `scripts/ci.sh` が通る (`misc` の `cross_build`。CI で確かめる)

## メモ

- `-- memcheck: skip` のケースは、ハーネス (`tests/lib.rs` の `memcheck_run`) が黙って valgrind を通さない。スキップの行は出ないので、`Counts` の変更は要らなかった。
  `memcheck skipped` を出すのは apps のハーネスの、valgrind が入っていないときだけ。
- 検出の証明は既存の `harness_selftest` の `valgrind_wrapper_reports_memory_errors` (解放後の読み → 終了コード 97 と `Invalid read`)。`check_native_linked` の経路そのものの自己テストはない。
- `ci-cases` が名前に合わないときは、ジョブ全体でケース 0 件なら `Counts` が失敗にする (レビューの指摘)。`apps` は memcheck の実行から外した (自分のハーネスが常に valgrind を動かし、数えるスイートがない)。
- 2026-12-27: CI で確かめた。`ci-memcheck: 1`・`ci-cases: net_tls_`・`ci-shards: cirkalang-run` の実行 52109290227 (9d3100ca の版) で、`net_tls` の 7 ケースのネイティブの実行 14 回がすべて valgrind を通り、外したケース 0、エラー 0 (抑制なし)。
- 2026-12-27: 全体の実行 52110730465 は misc の計画の試験 2 つだけが落ちた (9d3100ca で `apps` を外したとき、期待値を直していなかった)。3c340930 で期待値を直し、misc の実行 52115828745 と全体の実行 52119078892 が通った。
