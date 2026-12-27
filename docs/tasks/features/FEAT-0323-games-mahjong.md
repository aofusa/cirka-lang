# FEAT-0323: 麻雀のコア (`apps/games-core/mahjong/`) (Phase 3B-3)

- 状態: done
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

- [x] 向聴数・役・点数の既知の例と、シードを固定した対局の再現のテストが CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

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

修正 2

- 「宣言した打牌をロンされる」テストの期待を直した (平和・断幺九 30 符 2 翻 = 基本点 480、子のロン 1920 → 2000。23000/27000)。手で求めた他のテスト値も数え直した。
- 鳴かれた牌は、捨てた席の河 (`discards`) からは除き、`called` に残してフリテンに数える。ポンの後でも 5p の待ちにロンできないテストを足した。
- 鳴いた直後のカンのテストを、本当に直す前なら通らない手 (5p を 3 枚持ってポン) にした。
- `parseNumber` は先頭の 0 を読み飛ばしてから桁数を数える。


修正 3 (CI の games-1: 種つきの対局と CUI が `stack overflow`)

- 原因: `Mahjong.Tiles.pad3` (手牌と位置を 3 桁にそろえる) が `" " ++ pad3 s` と、同じ引数 `s` で自分を呼ぶ無限再帰だった。2 文字以下の牌名 (`5m`・`E`) と 1〜2 桁の位置で必ず止まらない。`renderTable` (`handText`) だけが使うので、描画しないテスト (`newTable` と `xPlayFull`) は通り、`the same seed gives the same hand` と、バナーの直後に卓を描く CUI の 12 件のケースだけが落ちた。探索 (向聴数・分解) や AI の再帰ではない (全局を打つテストが通っていた)。コンパイラの不具合でもない。
- 直し: `pad3 (" " ++ s)` にした (1 回ごとに 1 字増え、3 回以内で止まる。末尾呼び出し)。`pad3` と `handText` の単体テストを足した。
- 足したテスト: 種 1・5・11 と全 4 席の親で卓を描いて 136 枚を保つ。種 1 の配牌の文字列。種 1・11 の全局が終わり点数が保存される。配牌の向聴数 (種 1・2・3・5・11。値は全分割の総当たりの Python 版で求め、`Mahjong.Hand` のテストの値と一致を確かめた)。
- 12 件の CUI ケースの `.stdout` は次の bless で作る (手では書かない)。

修正 4 (CI の mahjong-2: 期待値の誤り)

- Python の写しは `shuffleList` が `acc` に cons するため山が逆順になる点を落としていた。直した写しは CUI のケース `quit`・`seed`・`dealer` の配牌とドラ表示牌と一致する。手書きの期待 (種 1 の手牌・向聴数) を作り直した。向聴数は総当たりと表の写しの 2 通りで一致を確かめた。
- 空の捨て牌の行が `discards: ` と空白で終わっていたので、`discards:` にした (捨て牌があるときは `discards: W`)。12 件の `.stdout` の該当行 60 行を同じ形に直した。
- 2026-12-25 完了: GitHub CI run 51861611810 (Phase 3 の候補 3、`ci-mode: bless`、シャード unit・cirkalang-run・cirkalang-rest・apps) で apps の 387 件がすべて成功した (麻雀の `cirka fmt --check`・`cirka lint`・単体テスト・CUI のケース、リーク 0)。全シャードは候補 4 の全体の実行で確かめる。
