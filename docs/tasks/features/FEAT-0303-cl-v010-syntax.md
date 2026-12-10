# FEAT-0303: CirkaLang v0.1.0 の AI-First 構文 (表層構文の刷新)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0263
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, ADR-151

## 概要

FEAT-0300 (v0.1.0 の仕様) の一部として、CirkaLang の表層構文を、人と AI (コードの生成・修正) が位置の揺れなく読み書きできる形に
刷新する。オフサイドルールをやめて明示のブロック `{ … }` と `;` にし、意味ごとに予約語と記号を分ける (関数の `fn`・場合分けの
`match`・多重度の `erased` / `lin` / `many`・暗黙引数の `[implicit …]`・洗練型の `refined(…)`・命題的等価の `===`)。

移行の間は構文のモード (`--syntax=legacy|v2`、`cirka.toml` の `syntax`、既定 legacy = v0.0.7 の構文) で両方を受け付ける。v2 の
パーサは既存の AST を作る。名前解決が構文から受け取るのはモジュールごとの 1 ビット (型の中の束縛されていない小文字の名前を暗黙引数に
するか。legacy はする、v2 は E1101) だけで、推敲・検査・Core への変換は構文を区別しない。Phase 1-2 (FEAT-0305) で推敲と検査を
両方の構文に共通の形で広げた (同じモジュールの後ろの関数への型・契約からの参照、変数の組への `match` を節と同じにコンパイル、
v2 の `requires` を関数全体の事前条件に)。v0.1.0 への版上げ (既定を v2 にし、`docs/design/cirkalang/spec-v0.1.0.md` と
`tests/workspace.rs` を更新) は Phase 1-4 で行う。以後の v0.1.0 の構文への改修は v0.1.X とする。

## 作業内容

- [x] Phase 1-1: 構文モードの切替・字句・レイアウトのバイパス・v2 パーサの基盤 (FEAT-0304)
- [x] Phase 1-2: 暗黙の束縛の廃止 (v2)・前方参照 (E1121 の緩和、循環は E1123)・`requires` の関数全体化・多引数の `match`・
      §9.1 の未決事項の確定 (FEAT-0305)
- [ ] Phase 1-3: 健全性の修正 (BUG-0074)・AI 向けの診断の強化と JSON の出力・`cirkalang-fmt` と `cirka fmt --to-v2`・
      `cirka bindgen` の v2 の出力・`cirka test --syntax=v2` の結合テスト (FEAT-0306)。既存の題材の書き換えは Phase 1-4
- [ ] Phase 1-4: v0.1.0 への版上げ (既定を v2 に、`spec-v0.1.0.md`、`tests/workspace.rs`、CHANGELOG)

## 受け入れ条件

- [ ] 既存の題材 (parse・run・fail) を v2 の構文で書いたものが同じ結果になる
- [ ] 移行の間、旧構文 (legacy) のテストが変わらず通る
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 作業の段取りと分担 (Claude が実装と `main` へのマージ、Antigravity がレビューと次の段の指示) の資料は `docs/artifacts/agy-handoff/`
  (git 管理外) にある。
- Phase 1-2 で legacy にも及んだ変更 (v0.1.0 の CHANGELOG に載せる。詳細は FEAT-0305 のメモ): 型・契約から後ろの関数を参照
  できる (以前の E1121 の一部が通る。v0.0.6 の `fail/refine/used_before_signature` は `run/v010/` へ移した)、変数の組への
  `case` が節と同じく変数を精密化する (ありえない選択肢は W1231、型が組の変数に依存して推論に頼っていた所は注釈が要る)、
  `partial` な関数の `case` は足りない場合で panic する。
