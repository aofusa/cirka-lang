# FEAT-0310: CirkaLang の Linter (`cirkalang-lint` と `cirka lint`)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0307
- 設計: [cirkalang/lint.md](../../design/cirkalang/lint.md) (ADR-190〜199), [01-architecture.md](../../design/01-architecture.md), [12-cirkalang.md](../../design/12-cirkalang.md)

## 概要

CirkaLang のソースを静的に調べ、未使用の定義や冗長な書き方を警告する Linter を用意する。AI エージェントが 1 ターンで直せるように、
各警告に適用できる修正案 (`suggestions`) を付ける。安全な修正は `cirka lint --fix` で自動に適用する。

追加の要求 (Antigravity、2026-12-20) による。Phase 2A の Lane B。

## 作業内容

- [x] クレート `crates/cirkalang-lint` を作る
  - 依存してよいのは `cirka-diagnostics`・`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-elab`・`cirkalang-check` だけ。外部クレートは使わない
  - `tests/workspace.rs` の `dependency_direction` に `LINT_DEPS` を追加し、`01-architecture.md` を更新する
- [x] 基盤 (P2A-L1)
  - ルール・コード・修正案 (`suggestions`)・修正の適用 (fix engine)・警告の抑止の仕組み
- [x] 初期のルール (P2A-L1)
  - 未使用の import
  - 未使用のローカル束縛
  - 未使用の非公開定義
  - 変数のシャドウイング
- [x] 追加のルール (P2A-L1b)
  - 到達できない分岐と冗長なパターン
  - 自明な、または重複した `refined` / `requires`
  - 不要な括弧
  - 冗長な `do`
- [x] CLI (P2A-L2)
  - `cirka lint [--fix] [--error-format=human|json] <file|pkg>`
  - `lib/cirkalang/` と `bench/` のソースに適用して確かめる

## 受け入れ条件

- [x] `lib/cirkalang/` と `bench/` のソースに対して、偽陽性 0・パニック 0 である
      (根拠: P2A-L2。`crates/cirka/tests/lint_sweep.rs` が lib の 28・bench の 14 のファイルを名指しして警告 0 を確かめ、`tests/cirkalang/` の
      すべてでパニック 0 と `--fix` の冪等を確かめる。全ジョブの run 51556820295 で通った。L1b の後も CI で確かめ続ける)
- [x] JSON の出力の修正案を、1 回の操作で適用できる
      (根拠: `lint_cli.rs` の、JSON の編集を 1 回で当てた結果が `--fix` と同じになるテスト。手順は lint.md §7)
- [x] テストを追加し `scripts/ci.sh` が通る (CI で確認する)
      (根拠: P2A-L1b の最後の全ジョブの run 51575931852 (5f7b084)。cargo のテスト 1089 件が成功・失敗 0・無視 4、
      ハーネス 2508 件が成功・失敗 0・スキップ 20。CI は `scripts/ci.sh` と同じ段を Docker のイメージで走らせる)

## メモ

Phase 2A Lane B。外部クレートは使わない。

### P2A-L1 (基盤と最初のルール)

- 設計は [cirkalang/lint.md](../../design/cirkalang/lint.md) に置き、`01-architecture.md` から参照する (12-cirkalang.md は大きいので分けた)。ADR-190〜193。
- API: `analyze` (テストを残した名前解決と推敲。誤りがあれば誤りを返す) → `lint(&Input, &Config)` → `apply_fixes`。ルールは名前解決の結果 (`rast`) を読み、
  import とコメントは `parse_with_surface` の AST と表層から読む。`cirkalang-check` は使わない (Z3 が要る。依存は許してある)。
- コードは `W1400`〜`W1499`: W1400 `lint-comment`、W1401 `unused-import`、W1402 `unused-local`、W1403 `unused-private`、W1404 `shadowing`。既定はすべて警告。
- 修正案は W1401 (import だけの行を消す) と W1402 (`_x` に改名。`_x` を指す使用があれば付けない) だけ。
- 偽陽性を避ける仕組み: 使用は有効範囲の同じ名前の束縛子をすべて使用済みにする、報告する束縛子はソースにその名前で書いたものだけ、
  仮引数はシグネチャ (依存型・`requires`・`ensures`) が使えば使用、インスタンス・結合の宣言・テストを持つモジュールが外れる import は報告しない、
  値を置き換える束縛 (`let x = f x`) は shadowing にしない。
- 抑止: `-- cirka-lint: allow(rule, …)` (次の項目) と `-- cirka-lint: allow-file(rule, …)`。
- `cirka lint [--syntax=…] [--error-format=…] FILES...` を最小の形で加えた (`crates/cirka/src/lint.rs`)。`--fix`・パッケージ・標準ライブラリへの適用は P2A-L2。
- テスト: `crates/cirkalang-lint/src/tests.rs` (ルールごとの陽性・陰性、両方の構文、抑止、設定、修正の適用、`analyze`)、`rules.rs` の単体テスト、
  `crates/cirka/src/lint.rs` の引数の解析、`tests/workspace.rs` の `LINT_DEPS`・`LINT_USERS`。
- レビューを受けて直した点:
  - トレイトの既定のメソッドの仮引数は、辞書の構成子の欄にあるシグネチャで使用を判断する。
  - `_x` という束縛子がモジュールにあれば、`_x` への改名を付けない。
  - W1401 はまとめて決める。すべて消しても一部だけ消しても、プログラムは変わらない。
  - 宣言の中に書いた `allow(…)` は、その宣言に効く。
  - `tests/workspace.rs` は、依存のすべての表を読む。
- 確認 (P2A-L1 の完了、2026-12-24):
  - CI:
    - run 51535217465 (7b81972。lint・unit・misc・cirkalang-rest で、書式だけが落ちた);
    - run 51539193953 (9ee3564。書式を直す実行で、clippy が `sliced_string_as_bytes` を 1 つ指摘した。unit・misc・cirkalang-rest は通った);
    - 全ジョブの run 51541914933 (6e13a33): cargo のテスト 1034 件が成功・失敗 0・無視 4、ハーネス 2466 件が成功・失敗 0・スキップ 15。
  - レビュー (読むだけ、2 つの観点と反証):
    - blocker 3 件: トレイトの既定のメソッドのシグネチャ、`_x` の二重の束縛 (E1109)、import の同時の削除で結合の宣言が外れる (出力が 9 から 5 に変わる)。
    - minor 1 件: 宣言の中の `allow(…)`。nit 1 件: 依存の表。
    - 7e4bf37・be5c574・9ee3564 で直した。確認のレビューの nit (古い説明) と clippy の指摘は 6e13a33 で直した。
  - 受け入れ条件の印は、P2A-L2 (CLI と標準ライブラリ・ベンチへの適用) の後に付ける。

### P2A-L2 (CLI の仕上げ)

- 設計: [cirkalang/lint.md](../../design/cirkalang/lint.md) §6〜§8、ADR-194〜196。
- `cirka lint [--fix] [--syntax=…] [--error-format=…] FILES...` (`crates/cirka/src/lint.rs`):
  - 引数はファイルかディレクトリ (`*.cirka` を再帰、ソート順。`cirka fmt` の `walk` を共有)。
  - `--fix`: 安全な修正を書く。原子的 (一時ファイルの改名・権限を引き継ぐ・変わらなければ書かない)。誤りのあるファイルは書かない。
    書く前に直したテキストを名前解決と推敲で読み直し (安全網)、誤りが出たら何も書かず内部の誤りとして報告する。ラウンドを繰り返すので冪等。
    残った警告を出す。
  - `lib/cirkalang` のファイルは `LIBRARY_SYNTAX`・ルートはライブラリだけで読む (`--syntax=` と周りの `cirka.toml` に左右されない)。
  - ファイルごとにソースの対応表を作り直す。
- JSON は変えない。当てはめ方を lint.md §7 に書き、テストで確かめる (規則は `code`、水準は `severity`、編集は `suggestions`)。
- テスト: `crates/cirka/tests/lint_cli.rs` (`--fix` の書き込み・冪等・残る警告・誤りのあるファイル・権限・ディレクトリ・使い方の誤り・
  JSON の 1 回での当てはめが `--fix` と同じ・ライブラリのモジュール)、`crates/cirka/tests/lint_sweep.rs` (`lib/cirkalang` と `bench/` の警告 0・
  `tests/cirkalang/` でパニック 0)、`crates/cirka/src/lint.rs` の引数の解析、`tests/support/mod.rs` の JSON の読み取り器。
- 最初の CI (run 51546701073) で `lib/cirkalang` と `bench/` に 100 件の警告 (W1402 90・W1404 10) が出た。1 件ずつ読んで分けた:
  - 偽陽性 (ルールを直した。回帰テストは `crates/cirkalang-lint/src/tests.rs`):
    - W1402 が多重度 0 (`erased`) の束縛子を報告していた (ケイパビリティの引数)。
    - W1404 が資源を渡していく書き方を報告していた: ラムダの仮引数 (`accept l (\l, r => …)`)、`b <- offer c; match b { Left c => … }`、
      隠される変数が未使用で W1402 が報告済みのもの (Vulkan の `done <- …; done <- …`)。
  - 真陽性: ライブラリとベンチマークの束縛子の名前を `_x` にした (名前だけの掃除。コードは変わらない)。`KEPT` の表は空のまま。
- レビューの指摘を直した: 重複の判定を正規のパスで、`write_at_once` を最初から元の権限で作り読み取り専用を拒む (`cirka fmt` も)、書く前に
  ファイルが変わっていないか確かめる、`apply_fixes` の並びを最小の編集の位置にする、sweep のファイルを 1 つずつ名指しする、
  `tests/cirkalang/` の写しに `--fix` をかけて内部の誤りがなく 2 回目が何も変えないことを確かめる。
- ラウンド 3 の指摘を直した: `--fix` の sweep は一時ディレクトリ (Drop で消す) の写しを使い、書いたファイルが 1 つもなければ失敗する
  (必ず直る種のプログラムを足す)、`impl` のメソッドの erased はトレイトの欄のシグネチャで決める、`origins` は名前でなく束縛子で引く、
  書き込めるかは開いて確かめる、`cirka fmt --to-v2` は全部が書き込めると確かめてから書く。
- 確認 (P2A-L2 の完了、2026-12-24):
  - CI:
    - run 51546701073 (af36f2b。最初のコンパイル。lib と bench の 100 件の警告で sweep だけが落ちた);
    - run 51550447986 (14a9d0d。lint・unit・misc・cirkalang-run・cirkalang-rest がすべて通った。sweep 3 件は 40.7 s);
    - 全ジョブの run 51553225093 (ceda76a): cargo のテスト 1064 件が成功・失敗 0・無視 4、ハーネス 2508 件が成功・失敗 0・スキップ 20;
    - run 51554412331 (f027c46。ラウンド 3。lint・unit・misc);
    - 全ジョブの run 51556820295 (b1d0135、この単位の最後): cargo のテスト 1068 件が成功・失敗 0・無視 4、ハーネス 2508 件が成功・失敗 0・スキップ 20。
  - レビュー (読むだけ):
    - 最初のレビュー (1 つの観点と反証) は minor 5 件と nit 1 件。
    - 2 回目 (確認) は medium 1 件 (sweep の写しが残る・何も書かなくても通る) と low 4 件。
    - 3 回目 (確認) は指摘なし。
  - 受け入れ条件の 3 つ目 (`scripts/ci.sh`) の印は、P2A-L1b の後に付ける。

### P2A-L1b (追加のルール)

- 設計: [cirkalang/lint.md](../../design/cirkalang/lint.md) §3.1、ADR-197〜199。コードは W1405 `unreachable-branch`・W1406 `trivial-contract`・
  W1407 `unneeded-parens`・W1408 `redundant-do` (`crates/cirkalang-lint/src/redundant.rs`)。既定はすべて警告。
- 4 つとも名前解決の結果ではなく、構文解析の AST と字句 (`Surface::tokens`) を読む。AST には括弧の節がない (括弧で囲んだ式は括弧の span を持つ) ので、
  括弧・`do`・`if`・`requires` は字句の位置で確かめ、ソースに書いてあるものだけを報告する。
- 調べたこと (コンパイラの W1231): 照合のコンパイル (`warn_unused`) が、`match`・`case`・`do` の束縛の選択肢と関数の節のうち先の選択肢に覆われるものを警告する。
  Linter はそこに何も足さず、照合が見ない `if` だけを扱う (リテラルの条件・同じ 2 つの枝。報告だけ)。
- 修正案を付けるのは、意味を変えないと分かる 3 つ: `requires (True)` と重複した `requires` の削除、不要な括弧の削除、型が分かっている所の `do` の削除
  (理由は lint.md §3.1・§5)。`if` の動かない枝・同じ枝・洗練の `| True`・仮引数の洗練を繰り返す `requires` は報告だけ。
- 「型が分かっている所」は、関数の節 (シグネチャがある) とテストの本体、およびそこにある `if` の枝・`match` の選択肢・`let` の本体。ラムダの本体・引数・
  演算子のオペランド・`do` の途中の文は含めない (推敲器が型を推論する所で、`do { e }` と `e` の経路が違う)。
- テスト: `crates/cirkalang-lint/src/tests.rs` (4 つのルールの陽性・陰性、両方の構文、修正後の推敲、抑止と設定)、`crates/cirka/tests/lint_cli.rs`
  (`--fix` が本物の Prelude で 4 つの修正を当て、冪等で、書く前の読み直しを通る。v2 と legacy)。lib と bench の掃引 (`lint_sweep.rs`) は変えない
  (警告 0 のまま)。
- 確認は CI で行う (この環境ではビルドしない)。結果は P2A-L1b の完了の報告に書く。

#### ラウンド 2 (CI とレビューの指摘)

- CI (run 51565607960): コンパイルは通り、cirkalang-lint 35 件・lint_cli 11 件・lint_sweep 3 件が成功。clippy の 2 件 (`collapsible_match`・`manual_map`) を直した。
- レビューの blocker: legacy は桁で決まるので、行の途中で文字数を変える修正 (W1408・W1407・P2A-L1 の W1402 の改名) が、同じ行の後ろで開くブロックの桁をずらす。
  `--fix` は読み直しで止まるが、JSON の修正案は壊す。`lint()` で legacy の全規則の修正案をまとめて調べ、危ない修正案は外す (警告は残す。lint.md §5)。
  ブロックを開く語の表は `layout::opens_block` に出して使う。
- minor/nit: `((a) : Type) -> a` の `(a)` は、`:` が続くので報告しない。`requires (True)` の削除が後ろの節を型に接してしまう所は空白を 1 つ残す。
- 足したテスト: legacy の 3 規則の桁、1 行で修正が残る例、穴の `if`・legacy の同じ枝、legacy の重複 `requires`・シグネチャの行・間のコメント・接した節、括弧の負例と `(Type)`・`(?h)`、
  `match`・`let`・`test` の `do`。修正はすべて推敲で読み直す (`fixed_and_analyzed`)。
- 条件が変数の `if c then e else e` は報告しない (ADR-197): 枝ごとに洗練された証明が要ることがある。

#### ラウンド 3 (テストの型)

- CI (run 51569449189): 3 件の契約のテストが、元のプログラムが小さな Prelude の上で推敲を通らず落ちた (`lint_with` は名前解決だけで、`analyze` は推敲まで読む)。
  小さな Prelude (`PRELUDE` + `CONTRACTS`) は、`requires` の前提 `{0 requires$ : {u$ : () | p}}` と洗練を推敲器が扱うのに要る宣言を持たない。ライブラリの Prelude
  (`lib/cirkalang/core/Prelude.cirka`、`include_str!`) の上で `fixed_and_analyzed_in(REAL, …)` で確かめるようにした (`cirkalang-lower` のテストと同じ手)。
- `analyze_in` は推敲の誤りを描画して返し、`assert_analyzes` が失敗の文に載せる。legacy の括弧の修正のテストも `fixed_and_analyzed` にした。

#### 確認 (P2A-L1b の完了、2026-12-24)

- CI:
  - run 51565607960 (3afcc2c。書式・clippy・単体): ビルドは通り、cirkalang-lint 35 件・lint_cli 11 件・lint_sweep 3 件 (lib と bench の警告 0) が成功。
    clippy の 2 件はラウンド 2 で直した;
  - run 51569449189 (8df9c51。cirkalang の段も): clippy は通り、cirkalang-run 145 件・verify-pass 25 件・verify-fail 34 件が成功。cirkalang-lint は
    39 件が成功し、3 件 (契約のテストの型) が落ちた。ラウンド 3 で直した;
  - run 51572775101 (5f7b084。書式・clippy・単体): すべて成功し、書式の差分もない。cirkalang-lint 42 件・lint_cli 11 件・lint_sweep 3 件;
  - 全ジョブの run 51575931852 (5f7b084、この単位の最後): cargo のテスト 1089 件が成功・失敗 0・無視 4、ハーネス 2508 件が成功・
    失敗 0・スキップ 20。
- レビュー (読むだけ):
  - 最初のレビュー (2 つの観点と反証):
    - blocker 2 件: legacy の桁をずらす修正 (W1408 の `do` の削除・W1407 の括弧の削除。P2A-L1 の W1402 の改名も同じ);
    - minor: `((a) : Type) -> a`・テスト・文書;
    - nit 1 件: `requires (True)` の削除で後ろの節が接する。
    - 網羅の観点の major は、反証で nit になった。
  - 2 回目 (確認): 指摘はすべて解消した。
    - nit 1 件 (1 行のブロックで慎重すぎる) は残す。
    - minor 1 件 (修正のテストの 1 つが推敲で読み直していない) をラウンド 3 で直した。主セッションが差分と run 51572775101 で確かめた。
- 受け入れ条件をすべて満たしたので、このチケットを done にする。
