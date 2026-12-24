# BUG-0151: `scripts/test-counts.py` が libtest の結果の語に続いたハーネスの要約を数え落とす

- 状態: done
- 重大度: minor
- 発見箇所: GitHub CI の run 51606733527 (`feat/p2a-vm` の ff3ecdc) の `report`
- 関連: FEAT-1036, FEAT-1037

## 現象

run 51606733527 の集計 (`@harness-cases`) が 2516 件と出た。同じコードの範囲の run 51602869915 は 2518 件で、どちらもログの
ハーネスの要約の行は同じ 42 行 (和は 2518 件) だった。差は `misc` のログの次の行で、`harness_selftest` の 2 件が数えられていない:

```text
test limits_child ... ok[harness-selftest] 2 passed, 0 failed, 0 skipped
```

## 再現手順

```sh
printf 'test limits_child ... ok[harness-selftest] 2 passed, 0 failed, 0 skipped\n' > glued.log
python3 -I scripts/test-counts.py glued.log    # @harness-cases 0 0 0 (2 0 0 が正しい)
```

## 期待される動作

ハーネスの要約は、行の頭にあっても、libtest の `test NAME ... ` の後 (結果の語の前でも後でも) にあっても 1 回数える。

## 原因

`--nocapture` では、libtest の `test NAME ... `・結果の語 (`ok` など)・改行と、ハーネスの要約の行が別々に書かれ、混ざりうる。
`TEST_PREFIX` は `test NAME ... ` の直後に要約が続く形だけを読み、結果の語の後に続く形を読まなかった。

## 修正

- [x] 回帰テストを追加 (`tests/workspace.rs` の `test_counts_reads_summaries_after_a_result_word`)
- [x] 修正 (`TEST_PREFIX` が、`test NAME ... ` と要約の間の結果の語を許す)

## メモ

- 数え落としは集計だけの誤りで、テストの結果と `--expect` の照合 (cargo のテストの数) には影響しない。
- CI: run 51611998606 (6b4575a、`ci-shards: lint,misc`) で書式・clippy・`misc` が通り、`test_counts_reads_summaries_after_a_result_word` が
  通った。直した集計は、run 51606733527 のログを 2518 件と数える (直す前は 2516 件)。
