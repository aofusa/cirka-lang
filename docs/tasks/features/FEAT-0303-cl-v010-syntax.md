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
パーサは既存の AST を作り、名前解決・推敲・検査・Core への変換は変えない。v0.1.0 への版上げ (既定を v2 にし、
`docs/design/cirkalang/spec-v0.1.0.md` と `tests/workspace.rs` を更新) は Phase 1-4 で行う。以後の v0.1.0 の構文への改修は v0.1.X とする。

## 作業内容

- [x] Phase 1-1: 構文モードの切替・字句・レイアウトのバイパス・v2 パーサの基盤 (FEAT-0304)
- [ ] Phase 1-2〜1-3: 残りの構文と既存の題材の書き換え (Phase 1-1 のレビューの後に決める)
- [ ] Phase 1-4: v0.1.0 への版上げ (既定を v2 に、`spec-v0.1.0.md`、`tests/workspace.rs`、CHANGELOG)

## 受け入れ条件

- [ ] 既存の題材 (parse・run・fail) を v2 の構文で書いたものが同じ結果になる
- [ ] 移行の間、旧構文 (legacy) のテストが変わらず通る
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 作業の段取りと分担 (Claude が実装と `main` へのマージ、Antigravity がレビューと次の段の指示) の資料は `docs/artifacts/agy-handoff/`
  (git 管理外) にある。
