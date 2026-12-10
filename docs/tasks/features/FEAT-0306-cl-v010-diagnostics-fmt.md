# FEAT-0306: v0.1.0 構文: 健全性の修正・AI 向けの診断・`cirka fmt --to-v2`・bindgen の v2 出力 (Phase 1-3)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303, FEAT-0305
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, [13-verification.md](../../design/13-verification.md), ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の 3 段目。Phase 1-4 で既定を v2 にし、既存のライブラリと題材を v2 へ書き換える前に、次を揃える。

- 洗練された仮引数を持つ関数を関数の値として渡すと証明義務が抜ける健全性の穴 (BUG-0074) を塞ぐ。
- コンパイラの診断を AI が読みやすくする。機械可読の JSON を出力し、ほかの言語や legacy の書き方からの誤記には書き換え例を付ける。
- 公式のフォーマッタ兼移行器を作る。`crates/cirkalang-fmt` と `cirka fmt [--check] [--to-v2] [--stdout]` で、v2 の正規の整形と
  legacy から v2 への自動変換を行う。
- `cirka bindgen` が v2 の構文で出力できるようにする。
- ネイティブの `cirka test --syntax=v2` を結合テストに含める。

Phase 1-2 のレビュー (Antigravity) の Phase 1-3 の指示に従う。

## 作業内容

- [ ] 項目 1: BUG-0074 を直す。洗練された仮引数を持つ関数を、洗練のない仮引数の関数の値として使う所で、`verify` は証明義務
      (証明できなければ E0501) を、`check` は実行時の検査を作る。証明済み・洗練の一致する所には実行時の検査もクロージャも残さない。
      BUG-0076 は、修正が局所的で安全ならこの段で直す
- [ ] 項目 2: 診断の強化
  - [ ] `cirka-diagnostics` に構造化した JSON の出力を加える (外部クレートなし)。`cirka` と `achc` に
        `--error-format=human|json` (既定 human) を加える
  - [ ] AI やほかの言語からの誤記と、legacy のモードで v2 のファイルを読んだ場合に、書き換え例の付いた案内を出す。
        §9.1 の未決事項 13・16 と Phase 1-2 で後回しにした文言を含む
- [ ] 項目 3: `crates/cirkalang-fmt` と `cirka fmt`
  - [ ] v2 → v2 の正規の整形 (冪等、コメントを保つ、§9.1 の正規の形、`effect` の操作の仮引数のラベルを保つ)
  - [ ] legacy → v2 の変換 (`--to-v2`)。ブロックコメント・タブ、シグネチャと節から `fn` と `match`、自動で束縛した型変数の宣言、
        legacy の `requires` の意味を変えない変換
  - [ ] ライブラリと実行のテストの代表を一時ディレクトリへ変換し、再整形の冪等性・`cirka check --syntax=v2`・
        `cirka run --syntax=v2` の出力の一致を確かめるテスト (ファイルの書き換えは Phase 1-4)
- [ ] 項目 4: `cirka bindgen --syntax=legacy|v2` (既定 legacy)。v2 ではブロックコメントを出さない。`vulkan_core.h` の v2 の出力の
      `cirka check --syntax=v2` の時間を Docker で計測する
- [ ] 項目 5: v2 の `test` 宣言を、ネイティブの `cirka test --syntax=v2` (リークの検査あり) で動かす結合テスト
- [ ] FEAT-0303 と設計書 (§9.1 の未決事項、ADR) を Phase 1-3 の変更に合わせる

## 受け入れ条件

- [ ] BUG-0074 の 4 つの再現 (legacy 3・v2 1) の回帰テストが `verify` と `check` の両方で通る。洗練の一致する所・証明済みの所で、
      最適化後の MIR / LLVM IR に検査が残らないことを確かめるテスト
- [ ] JSON の診断がすべての項目 (`code`・`severity`・`message`・`labels` (`file`・`line`・`col`・`end_line`・`end_col`・
      `byte_start`・`byte_end`・`message`・`primary`)・`notes`・`help`) を持ち、JSON として正しいことを `cirka` と `achc` の両方で
      確かめるテスト
- [ ] 誤記のパターンごとの回帰テスト (`tests/cirkalang/fail/`)
- [ ] `cirka fmt` の冪等性・コメントの保持・正規の形のテストと、`--to-v2` の変換の検証テスト
- [ ] `cirka bindgen --syntax=v2` の単体・結合テストと、`vulkan_core.h` の v2 の出力が `cirka check --syntax=v2` を通り、
      legacy と比べて遅くならないこと (Docker 内、リリースビルドで 3 回の計測)
- [ ] ネイティブの `cirka test --syntax=v2` をリークの検査ありで動かす結合テスト
- [ ] 旧構文 (legacy) のテストが変わらず通る (意図した変更は FEAT-0303 のメモと v0.1.0 の CHANGELOG の一覧に記録する)
- [ ] テストを追加し、Docker 内で `scripts/ci.sh` が通る

## メモ

- 段取りは Phase 1-2 と同じ。項目ごとに次の順で進め、重いジョブ (ビルド・テスト・Docker) は同時に 1 系統だけにする。
  1. 設計の調査
  2. 実装
  3. 独立した 2 本のレビュー (読み取り専用)
  4. 修正
  5. Docker での受け入れ
- Docker の確認は、切り離して走らせたスクリプトが書く終了の印のファイルを待つ形にした (Phase 1-2 で確認役が途中で戻り、ログを
  失ったため)。
- 番号: この段とこの後の Phase 1-4 は ADR-157〜、BUG-0080〜 を使う (`main` の作業と重ならないように分けた)。
