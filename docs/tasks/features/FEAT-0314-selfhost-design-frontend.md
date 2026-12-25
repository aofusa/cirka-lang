# FEAT-0314: セルフホストコンパイラの設計・字句解析・構文解析・名前解決 (Phase 3A-1)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0307, FEAT-0326
- 設計: [17-selfhost.md](../../design/17-selfhost.md) (FEAT-0314 で作る)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 1 番目。CirkaLang (v0.1.0 の v2 構文) で書くコンパイラ `selfhost/` を始める。
全体の設計 (受け付ける言語の範囲・各段の形・値の表現とランタイムとの境界・決定的な出力・ブートストラップの手順) を 17-selfhost.md に書き、字句解析・構文解析・名前解決までを作る。Stage 0 (Rust の `cirka`) でビルドし、トークンと AST を出力できる段階にする。

## 作業内容

- [x] 17-selfhost.md: セルフホストが受け付ける v2 の部分集合 (自分自身をその範囲で書く)・各段 (字句・構文・名前解決・型検査・Core と MIR と Perceus・LLVM IR)・値の表現とランタイムの ABI・決定的な出力・Stage 0〜3 の手順。ADR を書く
- [ ] `selfhost/` の骨格: `cirka.toml`・`src/main.cirka` (サブコマンド `check` / `build` / `run` / `emit-mir` / `emit-ll` の入口)・`README.md`
- [ ] `lexer.cirka`: v2 の字句 (位置付きのトークン・誤りの診断)
- [ ] `parser.cirka`: 部分集合の構文解析・AST・AST の出力
- [ ] `resolve.cirka`: 名前解決 (モジュール・import・局所の束縛) と診断

## 受け入れ条件

- [ ] `selfhost/` の全ソースが部分集合の中で書かれ、セルフホストの字句解析・構文解析・名前解決を誤りなく通る
- [ ] トークン・AST・名前解決のテスト (正常系と、位置付きの誤り) が CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る (`selfhost/`)
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


