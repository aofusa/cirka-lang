# FEAT-0325: 2D のダンジョン探索 (ローグライク) のコア (`apps/games-core/dungeon/`) (Phase 3B-3)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のボードゲーム。部屋と通路のダンジョンを進むターン制のゲーム。CUI で遊べ、Phase 5A の GUI 版がライブラリとしてそのまま呼べる形にする。
名前・登場するもの・見た目は独自のものにし、既存の作品のものを使わない。

## 作業内容

- [x] 部屋と通路のダンジョンの自動生成 (シードで再現できる)
- [x] ターン制の移動・戦闘・アイテム・階段・満腹度
- [x] CUI の表示と操作

## 受け入れ条件

- [x] シードを固定した生成と、決めた入力での進行の再現のテストが CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 実装 (2026-12-25、ブランチ `feat/p3b-dungeon`)。設計は [18-apps.md](../../design/18-apps.md) §8、判断は ADR-317 (地図と生成)・ADR-318 (状態とターン)・ADR-319 (CUI とテストの入口)。
- 配置: ライブラリ `apps/games-core/dungeon/` (`Dungeon.{Util,Map,Game,View,Keys,Scenario}`) と CUI の app `apps/games-core/dungeon/cui/` (`dungeon-cui`)。ソリティア・チェスと同じ 2 パッケージの形。乱数の生成器 (線形合同法) はソリティアの写しを `Dungeon.Util` に持つ (共通のパッケージができたら置き換える)。
- 題名は「Candlecrypt: the Lantern Heart」。モンスター 5 種・アイテム 8 種はすべて独自 (一覧は 18-apps.md §8.2)。
- 地図は `List Int` とアクセサ。`UArray` を使わなかった理由は ADR-317 に書いた。
- **CI でまだ確かめていない** (この環境ではビルドしない)。次を CI の結果で確かめ、受け入れ条件を埋める。
  - `cirka fmt --check` は、手で整形の規則を真似て書いたので、bless のパッチが要る見込み (`dungeon#fmt`・`dungeon-cui#fmt`)。
  - ケースの期待の出力 (`.stdout`・`.stderr`) は 1 つも手で書いていない。bless が要る: `heart`・`dump`・`arena`・`ambush`・`starve`・`badinput`・`badopt`・`badseed`・`badfloors`・`badscenario`・`usage`・`eof`・`noargs`・`seed3`・`seed3dump`・`seed3calm`・`seed21`。`.exitcode` は `badopt`・`badseed`・`badfloors`・`badscenario` に 2 を手で書いた。
  - bless の差分を読むときの見どころ: `starve` は 320 ターンで餓死し最後の画面に `Hunger gnaws at you.` が 11 行と `You die.`・要約が出る。`ambush` はモンスターに倒される。`heart` は 4 歩で勝つ。
  - ユニットテストのうち、乱数の結果に依存する主張は「十分な回数を繰り返せば必ず起きる」ものだけにした (戦うテストは HP 200 のヒーローで 40 回まで、死ぬテストは HP 1 で 40 回まで)。
- 受け入れ条件は、CI の結果 (リーク 0・fmt・lint・テスト) が出てから埋める。
- 修正 1 (CI の runner の停止とレビューへの対応): 無限に続くループを探したが、なかった (全再帰は入力・リスト・階の大きさか引数の数で止まる。EOF・知らないキー・終わったゲームは読みを止める)。念のため、1 行のキーを 2000 個までにし (`longline` のケースとテスト)、乱数に頼るテストを HP 5000 で死なない形にし (固定のシード 77 と 5 の脆さ)、アイテムが階段・心臓・開始に載る不具合 (約 2%) を直し、60 シードの 5 階分のテストと、10 桁のシード・負の階の数のケースを足した。bless が要る: `longline`・`badseed10`・`negfloors` の期待の出力。
- 2026-12-25 完了: GitHub CI run 51861611810 (Phase 3 の候補 3、`ci-mode: bless`、シャード unit・cirkalang-run・cirkalang-rest・apps) で apps の 387 件がすべて成功した (ダンジョンの `cirka fmt --check`・`cirka lint`・単体テスト・CUI のケース、bless の要った `longline`・`badseed10`・`negfloors` を含む、リーク 0)。全シャードは候補 4 の全体の実行で確かめる。
