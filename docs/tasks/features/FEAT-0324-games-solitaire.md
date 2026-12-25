# FEAT-0324: ソリティア (クロンダイク) のコア (`apps/games-core/solitaire/`) (Phase 3B-3)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のボードゲーム。CUI で遊べ、Phase 5A の GUI 版がライブラリとしてそのまま呼べる形にする。

## 作業内容

- [ ] クロンダイクの規則・合法な移動の検証
- [ ] アンドゥ・クリアの判定
- [ ] シードで再現できる配り

## 受け入れ条件

- [ ] 規則・アンドゥ・クリアの判定のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


