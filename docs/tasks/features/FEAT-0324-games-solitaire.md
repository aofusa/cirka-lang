# FEAT-0324: ソリティア (クロンダイク) のコア (`apps/games-core/solitaire/`) (Phase 3B-3)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のボードゲーム。CUI で遊べ、Phase 5A の GUI 版がライブラリとしてそのまま呼べる形にする。

## 作業内容

- [x] クロンダイクの規則・合法な移動の検証
- [x] アンドゥ・クリアの判定
- [x] シードで再現できる配り

## 受け入れ条件

- [x] 規則・アンドゥ・クリアの判定のテストが CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-25 (Phase 3B-3): 実装と設計を書いた。CI での確認はまだ (ビルドしていない)。受け入れ条件の 3 つはどれも CI の結果を待つ。
- 配置 (ADR-307): ライブラリ `apps/games-core/solitaire/` (`Solitaire.Cards`・`Solitaire.Game`、`test` ブロックのテスト) と、それに依存する app `apps/games-core/solitaire/cui/` (ケース)。設計は 18-apps.md §7、表現・配り・アンドゥは ADR-309。
- 引く枚数は 1 (既定) か 3 (`new SEED 3`)。アンドゥは状態を戻す方式。決めた山 (`deck`) で勝つ回帰 (全 76 手とアンドゥ 76 回) をライブラリのテストとケース `won` に置いた。
- ケースの `.stdout` は全部 bless で作る (シード 1 の配りがバナーに出るため)。bless のあとに、`won` の出力が `You won in 76 moves!` で終わること、`refusals` の文言が 18-apps.md の通りであることを確かめること。
- 限界: 自動で財団へ送る機能・ヒント・ソルバーはない (§7.7)。
- 2026-12-25 修正 1 回目: lint と、パイルのテストの札 (31 が 6 のハート) を直した。`deck` の読み込みをループにし、長い語の表示を縮めた (ケース `longinput`)。存在しないスートの文言を分け、`new SEED` が引く枚数を今のまま保つようにした。`refusals` の期待は手で更新した。
- 2026-12-25: Phase 3 の統合の候補 (BUG-0213・0214・0220 の修正と、エディタ・チェスとソリティア・シェルと電卓) の GitHub CI の全体の実行で CI の項目を確かめ、feat/phase3 に統合した。
