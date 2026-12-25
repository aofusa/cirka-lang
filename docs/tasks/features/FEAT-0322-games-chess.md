# FEAT-0322: チェスのコア (`apps/games-core/chess/`) (Phase 3B-3)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のボードゲーム。CUI で遊べ、Phase 5A の GUI 版がライブラリとしてそのまま呼べる形にする。

## 作業内容

- [ ] 盤と合法手の生成 (キャスリング・アンパッサン・昇格・チェック・チェックメイト・ステイルメイト)
- [ ] FEN の読み込み
- [ ] 簡単な探索の AI
- [ ] CUI の対局

## 受け入れ条件

- [ ] 合法手の数 (perft の既知の値) と FEN の例のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


