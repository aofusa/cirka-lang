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

- [x] 配牌・ツモ・打牌・鳴き (ポン・チー・カン)
- [x] 和了の判定・向聴数・基本の役・符と翻の点数
- [x] シードで再現できる CUI の対局

## 受け入れ条件

- [ ] 向聴数・役・点数の既知の例と、シードを固定した対局の再現のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

2026-12-25 (P3B-3 の 2 つ目の単位。ビルドなしで書き、CI で確かめる)

- 設計は [18-apps.md](../../design/18-apps.md) §6、ADR-310〜312。ライブラリ `apps/games-core/mahjong/` (`Mahjong.Tiles`・`Hand`・`Win`・`Score`・`Table`) と app `apps/games-core/mahjong/cui/` (`mahjong-cui`)。
- 1 局だけ。席 0 が人間、他は決定的な AI (鳴かない)。山は種の線形合同法、`--wall` で先頭を指定できる。
- 向聴数はスートごとの表の合成 (一般形)・七対子・国士無双の最小。和了は全分解と和了牌の入る場所ごとに採点して最大を採る。
- 省いたもの (一発・三色・一気通貫・東南戦など) は §6.8 に書いた。
- テスト: 各モジュールの `tests` (向聴数・和了・待ち・公開の点数・各役・符・卓の動き・鳴き・リーチ・流局・種ごとの 1 局の保存則) と、CUI のケース 17 件。
- **bless が要るもの**: ケース `quit`・`eof`・`illegal`・`seed`・`dealer`・`tsumo`・`riichi`・`ron`・`ronpass`・`pon`・`ponpass` の `.stdout` (手で書いたのは `help`・`badopt`・`badseed`・`baddealer`・`badwall`・`toomany` の 6 件だけ)。`ron`・`ronpass`・`pon`・`ponpass` は `--wall` で、AI の親が最初に `4m` を切る山にしてあるので、出力でロンやポンの問いが出ているか確かめる。`cirka fmt` の整形も bless で直す。
- CI の結果が出るまで受け入れ条件は付けない。

修正 1 (CI とレビューの指摘)

- `riichi` のケースの入力を CUI の記法 (`riichi N`) に直した。全ケースの入力の記法を見直した (`illegal` の `5z` はわざと不正)。
- 不明な語の写しは先頭 40 バイトまでにし (`echoWord`)、`stringOfCodes` を繰り返しにした。18 桁を超える数は数として読まない (`--seed 99999999999999999999` は案内つきで終了コード 2)。ケース `longword`・`bigseed` を足した。
- リーチ宣言の打牌がロンされたらリーチは成立せず、1000 点を戻す (`refundRiichi`)。テストを 2 つ足した (人間の宣言をロン・AI の宣言を人間がロン)。
- 山の最後の捨て牌には鳴けない。ポン・チーの直後はカンできない。鳴かれた牌は捨てた席の捨て牌から除く (`tileTotal` が 136 のまま)。テストを足した。
- bless が要る `.stdout`: 上のものに `longword` を足す。`bigseed` の `.stderr` は手で書いた。

