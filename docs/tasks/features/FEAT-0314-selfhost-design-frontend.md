# FEAT-0314: セルフホストコンパイラの設計・字句解析・構文解析・名前解決 (Phase 3A-1)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0307, FEAT-0326
- 設計: [17-selfhost.md](../../design/17-selfhost.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 1 番目。CirkaLang (v0.1.0 の v2 構文) で書くコンパイラ `selfhost/` を始める。
全体の設計 (受け付ける言語の範囲・各段の形・値の表現とランタイムとの境界・決定的な出力・ブートストラップの手順) を 17-selfhost.md に書き、字句解析・構文解析・名前解決までを作る。Stage 0 (Rust の `cirka`) でビルドし、トークンと AST を出力できる段階にする。

## 作業内容

- [x] 17-selfhost.md: セルフホストが受け付ける v2 の部分集合 (自分自身をその範囲で書く)・各段 (字句・構文・名前解決・型検査・Core と MIR と Perceus・LLVM IR)・値の表現とランタイムの ABI・決定的な出力・Stage 0〜3 の手順。ADR を書く
- [x] `selfhost/` の骨格: `cirka.toml`・`src/main.cirka` (サブコマンド `check` / `build` / `run` / `emit-mir` / `emit-ll` の入口)・`README.md`
- [x] `lexer.cirka`: v2 の字句 (位置付きのトークン・誤りの診断)
- [x] `parser.cirka`: 部分集合の構文解析・AST・AST の出力
- [x] `resolve.cirka`: 名前解決 (モジュール・import・局所の束縛) と診断 (`Resolve.cirka`・`Map.cirka`・`selfhost/lib/`)

## 受け入れ条件

- [x] `selfhost/` の全ソースが部分集合の中で書かれ、セルフホストの字句解析・構文解析・名前解決を誤りなく通る
- [x] トークン・AST・名前解決のテスト (正常系と、位置付きの誤り) が CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る (`selfhost/`)
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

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
- 2026-12-25 (P3A-1 の 2 単位目): 平衡木 `Map`・`selfhost/lib/` (`Prelude`・`Data.String`・`Std.IO`・`Std.Fs`・`Std.Env`・`Std.Process`)・`Prelude.names`・`Resolve` と `cirkas resolve` を作った。手元ではビルドしていない (CI で確かめる)。
  - 行数: `Map` 約 255 (単体テスト約 100 を含む)・`Resolve` 約 1,280 (単体テスト約 70 を含む)・`Text` 157・`Main` 292・`Parser` 1,097・`Ast` 296・`selfhost/lib` 約 600。予定 (750) より `Resolve` が大きい (モジュールの読み込みと import の検査を含めたため)。
  - 設計を 2 つ足した。ソースの `test`/`tests` を構文解析器が読み飛ばす (ADR-313)・`prim` の型の頭の `[implicit a : Type] ->` (ADR-314)。名前解決の規則は 17-selfhost.md §2.2。
  - `Prelude.names` は、本物の Prelude の公開の名前 (関数・`prim`・型・構築子・トレイトとそのメソッド) の 236 個。`tests/selfhost.rs` が、`parse_v2` の結果とのずれと、`selfhost/lib` の各ファイルが本物の構文解析器で読めること・本物のモジュールにない名前を公開していないことを確かめる (`misc` の担当に入れた。FEAT-0326 の `apps` の担当が入ったら移す)。
  - テスト: `selfhost/tests/cases/` に名前解決のケース 22 (出力 7・各誤り 11・使い方と読めないファイル 2・自分自身と `--lib` のモジュール 2・`lex`/`parse` の自分自身の対象を `Map`・`Resolve` に広げた)。期待の出力は手で書いた。
    単体テストは `cirka test selfhost`: `Map` 9・演算子の結合 10。最適化ありのビルドが止まる間 (BUG-0255) は、ケースは CI で動かせない。
  - 残り: 型検査 (FEAT-0315) 以降。Stage 0 の E1102 の扱いと同じ規則を実装したが、`resolve_self` が CI で通るかは未確認。
- CI: 候補 5 の全体の実行 (run 51879224758、2026-12-26) で、apps の段 (selfhost の項目すべて、`cirka fmt --check`・`cirka lint` を含む) とセルフホストの判定役のテストが通った。セルフホスト全体を `-O2` でビルドした実行 (run 51868715241) で、Stage 1 が共通のテストをStage 0 と同じ出力・終了コードで動かし (リーク 0)、ブートストラップが固定点に達した。
