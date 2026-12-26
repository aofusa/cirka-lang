# FEAT-0327: Phase 3 の統合・最終の検証・報告

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0314, FEAT-0315, FEAT-0316, FEAT-0317, FEAT-0318, FEAT-0319, FEAT-0320, FEAT-0321, FEAT-0322, FEAT-0323, FEAT-0324, FEAT-0325, FEAT-0326
- 設計: [17-selfhost.md](../../design/17-selfhost.md)・[18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の各単位を `feat/phase3` に統合し、最後に CI の全体・IR の同一性・性能を確かめて、`docs/artifacts/agy-handoff/phase3-report.md` に報告する。`main` へのマージは Antigravity の最終のレビューの後。

## 作業内容

- [ ] 単位ごとの統合と CI
- [ ] 最終の全体の実行・IR のゲート・性能の比較
- [ ] 掃除 (worktree・ビルドの生成物) と `AGENTS.md` の差分 0・秘密の検査
- [ ] 報告書

## 受け入れ条件

- [ ] 最終の実行が CI で通り、報告書を書く
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-25: 第 1 陣を統合した: BUG-0213 (結果の多い関数の末尾呼び出しを明示の `sret` に)・BUG-0214 (CI のメモリの上限と、ハーネスの出力の上限)・BUG-0220 (`Float` の表示が 64 バイトで切れる) と、FEAT-0319 (シェル)・0320 (電卓)・0321 (エディタ)・0322 (チェス)・0324 (ソリティア)。候補を GitHub CI の全体で確かめてから、feat/phase3 をその候補へ進めた。残り: FEAT-0323 (麻雀)・0325 (ダンジョン)・0314〜0318 (セルフホスト)。
