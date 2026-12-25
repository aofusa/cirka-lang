# FEAT-0322: チェスのコア (`apps/games-core/chess/`) (Phase 3B-3)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のボードゲーム。CUI で遊べ、Phase 5A の GUI 版がライブラリとしてそのまま呼べる形にする。

## 作業内容

- [x] 盤と合法手の生成 (キャスリング・アンパッサン・昇格・チェック・チェックメイト・ステイルメイト)
- [x] FEN の読み込み
- [x] 簡単な探索の AI
- [x] CUI の対局

## 受け入れ条件

- [x] 合法手の数 (perft の既知の値) と FEN の例のテストが CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-25 (Phase 3B-3): 実装と設計を書いた。CI での確認はまだ (ビルドしていない)。受け入れ条件の 3 つはどれも CI の結果を待つ。
- 配置 (ADR-307): ライブラリ `apps/games-core/chess/` (`Chess.Board`・`Chess.Rules`・`Chess.Search`、`test` ブロックのテスト) と、それに依存する app `apps/games-core/chess/cui/` (ケース)。設計は 18-apps.md §5、表現・探索は ADR-308。
- テスト: FEN の往復と拒否、perft の公開の値 (開始局面は深さ 4 の 197281 まで、Kiwipete は深さ 3 の 97862 まで、位置 3 は深さ 4、位置 4 (色違いも) と位置 5・6 は深さ 3)、キャスリング・アンパッサン・昇格・チェックメイト・ステイルメイト・50 手ルール、探索 (1 手詰め・取る手・決まった手)。
- ケースのうち、手で期待を書いたのは `illegal`・`perft`・`mate`。`game`・`moves`・`undo`・`go`・`help`・`stalemate`・`castling`・`eof` の `.stdout` は、bless で作る (AI の手や手の並びが入る)。bless のあとに差分を読むこと。
- 限界: 駒不足と繰り返しの引き分けは見ない。AI は深さ 2 が既定 (§5.7)。
- 2026-12-25 修正 1 回目: lint (単一式の `test` の `do`) を直し、FEN の検査を厳しくした (キングの数・端のポーン・チェック・アンパッサン・`K-`。ケース `badfen`)。履歴とアンドゥを `Chess.Game` に移し、`step` の長い語の表示を縮めた。`help` の期待は手で更新した。
- 2026-12-25: Phase 3 の統合の候補 (BUG-0213・0214・0220 の修正と、エディタ・チェスとソリティア・シェルと電卓) の GitHub CI の全体の実行で CI の項目を確かめ、feat/phase3 に統合した。
