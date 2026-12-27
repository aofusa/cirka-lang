# FEAT-0336: Phase 4 の統合・最終の検証・報告 (Phase 4 P4-5)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0328, FEAT-0329, FEAT-0330, FEAT-0331, FEAT-0332, FEAT-0333, FEAT-0334, FEAT-0335
- 設計: [19-dense-simd.md](../../design/19-dense-simd.md)・[15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)・[20-net-http.md](../../design/20-net-http.md)

## 概要

Phase 4 (Antigravity の指示書 `phase4-instructions.md`) の各単位を `feat/phase4` に統合する。最後に、CI の全体・IR の同一性・`ci-bench`・密数値配列のベンチを確かめて、`docs/artifacts/agy-handoff/phase4-report.md` に報告する。`main` へのマージはレビューの合格の後。

## 作業内容

- [ ] 単位ごとの統合と CI
- [ ] 最終の全体の実行・IR のゲート (既存の実行ファイルが変わらない)・`ci-bench`・`sgemm` と `Q4_0` の GFLOP/s と Rust との比
- [ ] 掃除と、`AGENTS.md` の差分 0・秘密の検査
- [ ] 報告書

## 受け入れ条件

- [ ] 最終の実行が CI で通り、報告書を書く
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-27: Phase 3 と、その間に直したバグ 7 本を main (b7cec28c) に統合した後に始めた。単位の枝は `feat/phase4` から切る。
- 並行する単位が衝突しないように、番号を先に割り当てる。ADR: P4-1 は 366〜369、P4-2 は 370〜373、P4-3 は 374〜377。バグ: P4-1 は BUG-0282・0283、P4-2 は BUG-0285・0287、P4-3 は BUG-0288・0289。
