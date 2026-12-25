# FEAT-0323: 麻雀のコア (`apps/games-core/mahjong/`) (Phase 3B-3)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のボードゲーム。CUI で遊べ、Phase 5A の GUI 版がライブラリとしてそのまま呼べる形にする。

## 作業内容

- [ ] 配牌・ツモ・打牌・鳴き (ポン・チー・カン)
- [ ] 和了の判定・向聴数・基本の役・符と翻の点数
- [ ] シードで再現できる CUI の対局

## 受け入れ条件

- [ ] 向聴数・役・点数の既知の例と、シードを固定した対局の再現のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


