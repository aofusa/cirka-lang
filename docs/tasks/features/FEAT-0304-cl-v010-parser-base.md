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

- [x] 構文のモード: フロントエンドのフラグ `--syntax=legacy|v2` (既定 legacy) と `cirka.toml` の `[package] syntax = "legacy" | "v2"`
      (`crates/cirka`)。v0.0.7 のテストと `cirka.toml` を変えない。Phase 1-4 で既定を v2 に切り替えられる形にする
- [x] 字句解析 (v2): 予約語 `fn`・`match`・`erased`・`lin`・`many`・`implicit`・`refined`・`effect`・`extern`・`struct`・`union`・`enum`・
      `borrow`・`borrowIO`、記号 `===`。タブは字句エラー (E1001)、`ω` は `many` へ誘導する字句エラー (E1001)。legacy の字句
      (文脈依存のキーワードを含む) は変えない
- [x] レイアウトのバイパス: v2 は `layout::layout` を通さず、明示のブロック `{ … }` と `;` で解析する (`parse_v2`・`parse_expr_v2`)
- [x] v2 のパーサ: `fn` (暗黙引数 `[implicit a : Type]`・多重度・`requires` / `ensures`・本体のブロック)、`match`、`do`、`data`、`trait`、
      `impl`、`effect`、`extern "C"`、`borrow` / `borrowIO`、`if` / `else if` / `else`、`tests` / `test`、`refined(x : A | p)`、`===`
- [x] 切り詰めた入力・不正な入力でパニックせず、ソース位置付きの診断を返す (エラー回復)
- [x] 設計書 (12-cirkalang.md §9.1) に v2 の文法 (この段の範囲) を書く

## 受け入れ条件

- [x] v2 の各構文 (`fn`・`match`・`data`・`trait`・`impl`・`effect`・`extern`・`borrow`・`refined`・`===`・`test`・タブと `ω` のエラー・
      切り詰め/不正な入力でパニックしない) の単体テストとスナップショットテストが通る
- [x] 既存の `tests/cirkalang/parse/` と `tests/cirkalang/fail/syntax/` (legacy) が変わらず通る
- [ ] Docker の中で `cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo test -p cirkalang-syntax` が通る
- [x] `AGENTS.md` に変更がない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

### 実装 (Phase 1-1、ブランチ `feat/cl-v010-syntax`)

- **構文のモード**: `cirkalang_syntax::Syntax { Legacy, V2 }` と `parse_with`。`cirkalang-resolve` は根のモジュールを
  `Options.syntax` で、取り込むモジュールを `Loader::syntax` (既定は根と同じ) で読む。`FsLoader` はライブラリの根
  (`own_roots` より後) を `LIBRARY_SYNTAX` (= legacy) で読む。`cirka` は `--syntax=legacy|v2` (不正な値は
  `unknown syntax mode in …` の診断) と `cirka.toml` の `[package] syntax` (不正な値は `line N: unknown syntax …`)。
  優先順位はパッケージの宣言 > `--syntax=` > `cirka::DEFAULT_SYNTAX` (legacy)。ワークスペースの各パッケージは
  それぞれの構文で読む。Phase 1-4 では `DEFAULT_SYNTAX` を、ライブラリを書き換えたら `LIBRARY_SYNTAX` を変える。
- **字句**: `lexer::lex_v2` (予約語・`===`・タブと `ω` の E1001・ブロックコメントなし)。legacy の字句は変えていない。
  あわせて列番号の計算を線形時間にした (1 行が長いと 2 乗になっていた。legacy の出力は同じ)。
- **パーサ**: `parser_v2.rs` (レイアウトを通さない再帰下降。戻るのは `do` の `p <- e` の判定だけ)。legacy の宣言の
  検査 (`extern_abi`・`check_effect_ops`・`check_impl_items` など) を `pub(crate)` にして共有し、同じ規則・同じエラー
  コードにした。入れ子は 256 段まで (E1004)。エラー回復は宣言の単位とブロックの項目の単位で、閉じていないブロックは
  その `{` を示して 1 回だけ報告する。エラーはソースの位置の順に並べる。
- **文法・設計判断・未決事項**: 12-cirkalang.md §9.1「v2 の文法 (Phase 1-1 の範囲)」に書いた。

### テスト

- 単体: `crates/cirkalang-syntax/src/tests_v2.rs` (字句・各構文が legacy と同じ AST になること・エラーの位置と回復・
  切り詰めと変異と記号の乱列でパニックしないこと・5000 段の入れ子)、`tests.rs` (列番号)、`cirkalang-resolve`
  (モジュールごとの構文・ライブラリの構文)、`cirka` (`--syntax=`・`cirka.toml`・ローダ・v2 のプログラムを Prelude
  付きで Core まで通す)。
- スナップショット: `tests/cirkalang/parse-v2/` (`.ast`。`-- same-ast-as: parse/x.cirka` を持つものは legacy の AST と
  一致することも確かめる) と `tests/cirkalang/fail/syntax-v2/` (`.stderr`)。`tests/cirkalang.rs` の
  `cirkalang_parse_v2_snapshots` / `cirkalang_syntax_v2_errors`。

### 確認 (worktree、Docker の外、2026-12-10)

| コマンド | 結果 |
|----------|------|
| `cargo test -p cirkalang-syntax` | 32 passed |
| `cargo test -p cirkalang-resolve` | 10 passed |
| `cargo test -p cirka` | 7 passed |
| `cargo test -p cirka-integration --test cirkalang -- cirkalang_parse_snapshots cirkalang_syntax_errors cirkalang_parse_v2_snapshots cirkalang_syntax_v2_errors` | 4 passed (legacy の `parse/` 14 件と `fail/syntax/` 8 件は変更なし。v2 は `parse-v2/` 13 件・`fail/syntax-v2/` 13 件) |
| `cargo clippy -p cirkalang-syntax -p cirkalang-resolve -p cirka -p cirka-integration --all-targets -- -D warnings` | 警告なし |
| `cargo fmt --all -- --check` | 差分なし |

Docker の中での確認 (`cargo clippy --workspace`・`scripts/ci.sh`) は未実施 (受け入れ条件の残り 2 つ)。

### 既知の制限・注意

- v2 でまだ書けないもの (§9.1 の未決事項): 複数の節の関数、複数の名前のシグネチャと束縛子、領域に名前を付ける借用、
  引数付きの `let`・`where`、ブロックコメント。
- `f(x, y)` は `f` を組に適用する式で、構文エラーではなく型エラーになる。
- 等式の並びの代わりに `match` で書いた関数で、依存型のパターン照合と停止性の判定が弱くならないかは未確認 (Phase 1-2 で
  既存の題材を書き換えて確かめる)。
- 範囲外で見つけた問題: legacy のパーサは入れ子の深さに上限がなく、10 万段の括弧 (約 200 KB の入力) で 256 MiB の
  スタックを使い果たして異常終了する (v2 は 256 段で E1004)。バグチケットの起票が必要。
