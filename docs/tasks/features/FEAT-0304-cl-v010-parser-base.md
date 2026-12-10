# FEAT-0304: v0.1.0 構文: 構文モードの切替・字句・レイアウトのバイパス・v2 パーサの基盤 (Phase 1-1)

- 状態: done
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
- [x] Docker の中で `cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo test -p cirkalang-syntax` が通る
- [x] `AGENTS.md` に変更がない
- [x] テストを追加し `scripts/ci.sh` が通る (v2 に関わる段はすべて通過。ci.sh 全体の残りの失敗 3 件は `main` の aCHC の既存の
      不整合で、この範囲の外。下の「Docker での確認」)

## メモ

### 実装 (Phase 1-1、ブランチ `feat/cl-v010-syntax`)

- **構文のモード**: `cirkalang_syntax::Syntax { Legacy, V2 }` と `parse_with`。既定は `Syntax::DEFAULT` (legacy) の 1 か所
  (`Default` の実装も同じ。`cirkalang_resolve::Options` の既定と `cirka` が使う)。`cirkalang-resolve` は根のモジュールを
  `Options.syntax` で、取り込むモジュールを `Loader::load` が本文と一緒に返す構文 (`Source.syntax`。`None` なら根と同じ) で
  読む。`FsLoader` はライブラリの根 (`own_roots` より後) を `LIBRARY_SYNTAX` (= legacy) で読む。`cirka` は `--syntax=legacy|v2`
  (不正な値は `unknown syntax mode in …` の診断) と `cirka.toml` の `[package] syntax` (不正な値は `line N: unknown syntax …`)。
  `--syntax=` はビルドするパッケージ (単一のファイルではそのディレクトリのモジュール) の構文で、その `syntax` より優先する
  (`Workspace::root_syntax`。aCHC の `--ownership=` と同じ)。依存するパッケージはそれぞれの `syntax`、なければ既定で読む。
  Phase 1-4 では `Syntax::DEFAULT` を、ライブラリを書き換えたら `LIBRARY_SYNTAX` を変える。
- **字句**: `lexer::lex_v2` (予約語・`===`・タブと `ω` の E1001・ブロックコメントなし)。legacy の字句は変えていない。
  あわせて列番号の計算を線形時間にした (1 行が長いと 2 乗になっていた。legacy の出力は同じ)。
- **パーサ**: `parser_v2.rs` (レイアウトを通さない再帰下降。戻るのは `do` の `p <- e` の判定だけ)。legacy の宣言の
  検査 (`extern_abi`・`check_effect_ops`・`check_impl_items` など) を `pub(crate)` にして共有し、同じ規則・同じエラー
  コードにした。入れ子は 256 段まで (E1010。新しいコード)。エラー回復は宣言の単位とブロックの項目の単位で、閉じていない
  ブロックはその `{` を示して 1 回だけ報告する。ブロックに書けない宣言は、`{` と `}` の釣り合い (前もって線形時間で計算する)
  を見て、閉じ忘れか、ブロックの中に置かれた宣言 (E1003) かを分ける。エラーはソースの位置の順に並べる。
- **文法・設計判断・未決事項**: 12-cirkalang.md §9.1「v2 の文法 (Phase 1-1 の範囲)」に書いた。

### レビューの指摘への対応 (2026-12-10)

- **添字のある型のフィールドの形の構築子** (`data Vect(a : Type) -> (erased n : Nat) -> Type { VNil; VCons a; }` が TT Lint の
  ICE になっていた): `->` の型が構文の上で関数型なら構築子ごとに E1002 (型の形を案内する)。それ以外の `->` の型や、型を持つ
  構築子と混ざるときは legacy の GADT の形の型 `C : f1 -> … -> T p1 … pn` にする (§9.1 設計判断 16)。関数型の別名を
  `->` の型にすると legacy と同じく推敲の E1201 / E1200 になる。
- **閉じていない `data` / `extern` のブロック**が報告されなかった: 書けない宣言の予約語の所 (先の括弧が釣り合わないとき) と
  ファイルの終わり (それまでのエラーの有無によらない) で報告する。extern のブロックの関数の本体の E1007 はブロックの `{` も示す。
- **式のブロックの中の宣言**がいつも `}` の閉じ忘れになっていた: 先の `{` と `}` の釣り合いで分け、閉じるなら E1003
  「宣言はブロックの中に書けない」(局所関数を案内) として読み飛ばし、ブロックを読み続ける。式の位置の `fn` は項目のエラー。
- **構文のモードの優先順位**: `--syntax=` はビルドするパッケージの `syntax` より優先し、依存するパッケージには効かない。
  既定は `Syntax::DEFAULT` の 1 か所。`Loader::syntax` をやめ、`Loader::load` が本文と構文を一緒に返す (読めないプログラムの
  ファイルの代わりにライブラリを読んだとき、ライブラリを v2 で読んでいた)。
- **同じ AST の比較**: `same()` と `-- same-ast-as:` は `print_module` (多重度や暗黙の引数などを省く) ではなく、位置を除いた AST
  全体 (`print::structure`) を比べる。ハーネスは不正なヘッダと読めないファイルで失敗する。比べ直しても違いはなかった。
- **統合テスト**: `packages/mixed_syntax` (v2 のアプリ、`syntax` のない legacy の依存、v2 の依存。ビルドして実行)、
  `cirkalang_packages_in_two_syntaxes` (`--syntax=v2` が legacy の依存に効かないこと、`--syntax=legacy` がアプリの `syntax` より
  優先すること、v2 のライブラリの生成した根のモジュールでの検査と、`cirka test` と同じ `--list` と番号の引数でのテストの実行)、
  run テスト `run/v010/syntax_v2.cirka` (`-- syntax: v2`。インタプリタとネイティブ)。
- **診断**: `if (x === 1)`、`[Show a] -> T` (型の中の制約)、多重度でない所の `ω` の重複、足りない `;` の位置、名前のない `fn`、
  ほかの言語の書き方 (`let mut`・`private import`・`impl Show a =>`・トップレベルの `struct`・末尾の `,`・`-> n = n`・
  `a === b === c`)、入れ子の上限を E1010 に、タブはファイルに 1 つ (§9.1 設計判断 13・14・17)。
- **文書**: §9.1 (EBNF の空の `dparams` と 1 つ以上の文の `do`、設計判断、未決事項 15〜17)、01-architecture.md、10-testing.md、
  ADR-151、tasks.md の進捗の数。

### テスト

- 単体: `crates/cirkalang-syntax/src/tests_v2.rs` (字句・各構文が legacy と同じ AST (位置を除く全体) になること・エラーの
  位置と回復・閉じ忘れと置き違えた宣言・添字のある型の構築子・ほかの言語の書き方の案内・切り詰めと変異と記号の乱列で
  パニックしないこと・5000 段の入れ子)、`tests.rs` (列番号)、`cirkalang-resolve` (モジュールごとの構文・ライブラリの構文・
  読めないファイルの代わりに読んだライブラリの構文)、`cirka` (`--syntax=`・`cirka.toml`・ローダ・フラグの範囲・v2 の
  プログラムと `->` の型のある `data` を Prelude 付きで Core まで通す)。
- スナップショット: `tests/cirkalang/parse-v2/` (`.ast`。`-- same-ast-as: parse/x.cirka` を持つものは legacy の AST と
  一致することも確かめる) と `tests/cirkalang/fail/syntax-v2/` (`.stderr`)。`tests/cirkalang.rs` の
  `cirkalang_parse_v2_snapshots` / `cirkalang_syntax_v2_errors`。
- 統合: `tests/cirkalang/packages/mixed_syntax` (`cirkalang_packages` と `cirkalang_packages_in_two_syntaxes`)、
  `tests/cirkalang/run/v010/syntax_v2.cirka` (`cirkalang_run`)。

### 確認 (worktree、Docker の外、2026-12-10、レビューの指摘への対応の後)

| コマンド | 結果 |
|----------|------|
| `cargo test -p cirkalang-syntax` | 36 passed |
| `cargo test -p cirkalang-resolve` | 10 passed |
| `cargo test -p cirka` | 8 passed |
| `cargo test -p cirka-integration --test cirkalang` | 20 passed、2 failed (下記)。legacy の `parse/` 14 件と `fail/syntax/` 8 件は変更なし。v2 は `parse-v2/` 14 件 (うち `-- same-ast-as:` 5 件)・`fail/syntax-v2/` 20 件。`cirkalang_packages` (`mixed_syntax` を含む)・`cirkalang_packages_in_two_syntaxes`・`same_ast_as_rejects_malformed_headers` も通る |
| `cargo clippy -p cirkalang-syntax -p cirkalang-resolve -p cirka -p cirka-integration --all-targets -- -D warnings` | 警告なし |
| `cargo fmt --all -- --check` | 差分なし |

失敗した 2 つ (`cirkalang_run`・`cirkalang_support_bytes_write_clamps`) は、ホストに `clang-23` がなく、ネイティブの段を実行できない
ため。`cirkalang_run` の 108 件は 7 件が飛ばされ (Z3・OpenBLAS・glslc がない)、101 件がすべてこの理由で失敗した。そのうち C の
補助がなく (3 件は補助のコンパイルで失敗)、インタプリタで実行する (12 件は `-- skip-backend: interp`) 86 件は、インタプリタの段
(-O0 と -O2 の出力・終了コード・リーク) を通った。`run/v010/syntax_v2.cirka` はホストの LLVM 18
(`CIRKA_CLANG=clang-18 CIRKA_OPT=opt-18 CIRKA_LLC=llc-18`) でネイティブの段まで通る。

### Docker での確認 (2026-12-10、Sonnet のサブエージェントが実行)

worktree を `/work`、専用の target を `/work/target` にマウントした。HEAD 523e9b7:

| コマンド | 結果 |
|----------|------|
| `cargo fmt --all -- --check` | 差分なし |
| `cargo clippy --workspace --all-targets -- -D warnings` | 警告なし |
| `cargo test -p cirkalang-syntax` / `-p cirkalang-resolve` / `-p cirka` | 36 / 10 / 8 passed |
| `cargo test -p cirka-integration --test cirkalang -- cirkalang_parse cirkalang_syntax` | 4 passed (legacy と v2 のスナップショット・診断) |
| `cargo test -p cirka-integration --test workspace` | 4 passed (`dependency_direction`・`doc_links_resolve` を含む) |
| `scripts/build-runtime.sh` → `cargo test -p cirka-integration --test cirkalang` | 22 passed (LLVM 23 でのネイティブの実行、Z3 の検証、v2 の実行と 2 構文のパッケージを含む) |

`scripts/ci.sh` 全体:

- 1 回目 (523e9b7): achc-desugar の単体テスト 2 件が失敗した。`main` の b05434a (BUG-0061) が `Cirka.Prim` の記述子の
  関数の型を変えたのに、単体テストの写しが古かった。aCHC の作業ブランチの修正を 0d2cbe0 として取り込んだ。
- 2 回目 (0d2cbe0): fmt・clippy・ランタイム・単体テストは通り、`tests/achc.rs` の 3 件で止まった。どれも `main` から来た aCHC
  の問題で、v2 の変更とは関係しない: `achc_desugar`・`achc_mir` の期待値の新しい名前の番号のずれ (基礎ライブラリが
  増えた。aCHC の作業ブランチで更新済み) と、`h5/io_handle_fds` に GHC との比較を外すヘッダがない (aCHC の作業ブランチの
  5e8d16d で修正)。aCHC の作業ブランチを `main` に入れた後、`main` を取り込んで ci.sh 全体を確かめ直す (FEAT-0305)。

Antigravity の機能・性能のレビュー (2026-12-10) で合格した。binary-trees の legacy と v2 (単一の `fn` と `match`) で、
-O2 の LLVM IR は 1 行も違わない。

### 既知の制限・注意

- v2 でまだ書けないもの (§9.1 の未決事項): 複数の節の関数、複数の名前のシグネチャと束縛子、領域に名前を付ける借用、
  引数付きの `let`・`where`、ブロックコメント。
- `f(x, y)` は `f` を組に適用する式で、構文エラーではなく型エラーになる。
- 等式の並びの代わりに `match` で書いた関数で、依存型のパターン照合と停止性の判定が弱くならないかは未確認 (Phase 1-2 で
  既存の題材を書き換えて確かめる)。
- 範囲外で見つけた問題: legacy のパーサは入れ子の深さに上限がなく、10 万段の括弧 (約 200 KB の入力) で 256 MiB の
  スタックを使い果たして異常終了する (v2 は 256 段で E1010)。長い式の推敲と Core への変換が超線形であることとあわせて
  BUG-0069 に起票した。
