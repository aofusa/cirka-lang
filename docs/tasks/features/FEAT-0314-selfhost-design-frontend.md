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
- [x] `selfhost/` の骨格: `cirka.toml`・`src/main.cirka` (サブコマンド `check` / `build` / `run` / `emit-mir` / `emit-ll` の入口)・`README.md`
- [x] `lexer.cirka`: v2 の字句 (位置付きのトークン・誤りの診断)
- [x] `parser.cirka`: 部分集合の構文解析・AST・AST の出力
- [ ] `resolve.cirka`: 名前解決 (モジュール・import・局所の束縛) と診断

## 受け入れ条件

- [ ] `selfhost/` の全ソースが部分集合の中で書かれ、セルフホストの字句解析・構文解析・名前解決を誤りなく通る
- [ ] トークン・AST・名前解決のテスト (正常系と、位置付きの誤り) が CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る (`selfhost/`)
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-25 (P3A-1 の 1 単位目): 設計 (17-selfhost.md、ADR-293〜299)・骨格・字句解析を作った。手元ではビルドしていない (CI で確かめる)。
  - モジュールは言語の規則に合わせて `src/Main.cirka`・`src/Lexer.cirka`・`src/Diag.cirka`・`src/Text.cirka` (指示書の `main.cirka`・`lexer.cirka` との対応は 17-selfhost.md §3)。
  - `cirkas lex [--check] FILE...` がトークンを出す。字句は spec §2 の全体を読む。ブロックコメントは字句では見ない
    (`/*` `*/` は予約の演算子の誤り、`{-` 〜 `-}` は構文の誤りになる)。
  - テスト: `selfhost/tests/cases/` の 19 ケース (トークンの出力 3・各字句の誤り 7・2 ファイル・自分自身の全ファイル・ないファイル・使い方と help 6)。
    期待の出力は、字句の規則を Python で書き直した模型で作った。CI で差があれば、どちらが規則に合うかを見て直す。
  - 設計の査読を受けて設計を直した (exit と panic のリークの検査・`--clang`/`--runtime-dir`・網羅の検査・Prelude の名前との重なり・Core を作らない予算の削減。ADR-293・295・296・297 を改訂)。
  - 構文解析 (`Ast`・`Parser`、`cirkas parse [--check]`) も作った。最初の誤りで止まる。演算子の列は書かれたまま残し、結合は名前解決で決める。
    テスト: 自分自身の全ファイルの構文解析・構文の誤り 5 つ。`parse_basic` (構文木の出力) は期待の出力を手で書いていないので、bless が要る。
  - 残り: 名前解決 (`Resolve`・`Map`、Prelude の名前の一覧 `selfhost/lib/Prelude.names` とその検査のテスト)・`selfhost/lib/` を次の単位で作る。
