# FEAT-1048: ランタイムのほかの同期の部分の単体テストを ThreadSanitizer で動かす

- 状態: todo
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

- [ ] `cirka-runtime` の単体テストのうち、スレッドをまたぐもの (`MVar`・チャネル・スレッド・イベントループの遠隔・`blocking` など) を洗い出す
- [ ] それらを `runtime-tsan` の絞り込みに足す (テストの名前の前置きか、モジュールごとの複数の実行)。TSan で動かないもの (`fork` など) は理由を書いて外す
- [ ] 報告が出たら、本物の競合はバグとして直し、偽の報告は理由を書いて抑える
- [ ] `scripts/test-counts.py` の `[tsan]` の数え方と `--require-passed` が、足した実行でも働くことを確かめる

## 受け入れ条件

- [ ] 洗い出した単体テストが `runtime` のジョブで ThreadSanitizer の下で通る
- [ ] 10-testing.md・05-runtime.md §9.7 に、TSan で動かす単体テストの範囲を書く
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-27: BUG-0322 の作業で起票した。std を計装しないと、std 自身の同期と `Arc` の fence に偽の競合が報告されるので、`-Zbuild-std` は外せない。
