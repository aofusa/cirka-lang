# FEAT-0304: v0.1.0 構文: 構文モードの切替・字句・レイアウトのバイパス・v2 パーサの基盤 (Phase 1-1)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の最初の段。構文のモードを切り替えられるようにし、v2 の字句解析と、レイアウト規則を通さない
v2 のパーサの基盤を作る。v2 の構文は既存の AST (`ast::Module`・`ast::Expr`) に変換する。

## 作業内容

- [ ] 構文のモード: フロントエンドのフラグ `--syntax=legacy|v2` (既定 legacy) と `cirka.toml` の `[package] syntax = "legacy" | "v2"`
      (`crates/cirka`)。v0.0.7 のテストと `cirka.toml` を変えない。Phase 1-4 で既定を v2 に切り替えられる形にする
- [ ] 字句解析 (v2): 予約語 `fn`・`match`・`erased`・`lin`・`many`・`implicit`・`refined`・`effect`・`extern`・`struct`・`union`・`enum`・
      `borrow`・`borrowIO`、記号 `===`。タブは字句エラー (E1001)、`ω` は `many` へ誘導する字句エラー (E1001)。legacy の字句
      (文脈依存のキーワードを含む) は変えない
- [ ] レイアウトのバイパス: v2 は `layout::layout` を通さず、明示のブロック `{ … }` と `;` で解析する (`parse_v2`・`parse_expr_v2`)
- [ ] v2 のパーサ: `fn` (暗黙引数 `[implicit a : Type]`・多重度・`requires` / `ensures`・本体のブロック)、`match`、`do`、`data`、`trait`、
      `impl`、`effect`、`extern "C"`、`borrow` / `borrowIO`、`if` / `else if` / `else`、`tests` / `test`、`refined(x : A | p)`、`===`
- [ ] 切り詰めた入力・不正な入力でパニックせず、ソース位置付きの診断を返す (エラー回復)
- [ ] 設計書 (12-cirkalang.md §9.1) に v2 の文法 (この段の範囲) を書く

## 受け入れ条件

- [ ] v2 の各構文 (`fn`・`match`・`data`・`trait`・`impl`・`effect`・`extern`・`borrow`・`refined`・`===`・`test`・タブと `ω` のエラー・
      切り詰め/不正な入力でパニックしない) の単体テストとスナップショットテストが通る
- [ ] 既存の `tests/cirkalang/parse/` と `tests/cirkalang/fail/syntax/` (legacy) が変わらず通る
- [ ] Docker の中で `cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo test -p cirkalang-syntax` が通る
- [ ] `AGENTS.md` に変更がない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ
