# FEAT-0307: v0.1.0 構文: 健全性の修正・ライブラリとテストの v2 への移行・v0.1.0 への版上げ (Phase 1-4)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303, FEAT-0306
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, [13-verification.md](../../design/13-verification.md), ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の 4 段目で、最後の段。既定の構文を v2 にして CirkaLang を v0.1.0 に上げる。その前に、
Phase 1-3 で見つけた洗練型の健全性の穴を塞ぎ、§9.1 の残りの未決事項を確定する。標準ライブラリ・ベンチ・主なテストを v2 の構文に
書き換え、legacy の構文のテストは互換の確認として残す。

Phase 1-3 のレビュー (Antigravity) の Phase 1-4 の指示に従う。

## 作業内容

- [ ] 項目 1: 洗練型の健全性の穴を塞ぐ
  - [ ] BUG-0080: データ型と `IO` の型の引数の中の洗練型を、変位に沿って比べる (共変の位置で洗練を忘れるのは通し、足すのは
        E1200 にして要素ごとの検査を案内する。反変と不変の位置は厳密に比べる)。関数の結果の洗練から解いたメタ変数も含める
  - [ ] BUG-0081: トレイトで多相な関数を洗練型で具体化したとき、結果を洗練された値と見なさない (§9.1 の未決事項 28・30)
  - [ ] BUG-0082: 洗練の探索 (検査・仮定・強制子・厳密な単一化) のすべてで型の別名を展開する (未決事項 31)
  - [ ] BUG-0072: 未決事項 19 の確定とあわせて直す
  - [ ] BUG-0073・BUG-0075: 局所的に直せるなら直す。大きければ v0.1.X に送り、`spec-v0.1.0.md` の対象外とこのメモに書く
  - [ ] 証明済みのコードと `--contracts=off` のコードの MIR と LLVM IR に実行時のコストが増えないことを回帰テストで確かめる
- [ ] 項目 2: §9.1 の未決事項 8・9・10・12・19・22・23・25・27〜32・34・35 と FEAT-0300 のメモ (BUG-0050 の終了コード) を確定し、
      ADR の表と §9.1 に記録する。18・26・33 は v0.1.X に送り、`spec-v0.1.0.md` の対象外に書く
- [ ] 項目 3: v2 への移行と既定の切替
  - [ ] 標準ライブラリ (28 ファイル) を v2 に書き換える。`vulkan/Vulkan/Sys.cirka` は `cirka bindgen --syntax=v2` で作り直し、
        legacy の版と宣言と型が一致することを確かめる。残りは `cirka fmt --to-v2` で変換する。`LIBRARY_SYNTAX` を v2 にする
  - [ ] 既定の構文 (`Syntax::DEFAULT`) を v2 にする。`cirka.toml` の `edition = "0.1.0"` と `syntax = "legacy"` を確かめる
  - [ ] ベンチ (13 題材) を v2 に書き換え、出力の一致と `main` との `-O2` の LLVM IR を比べる
  - [ ] legacy のテストは legacy の構文の明示で残し、主なテストとパッケージのテストを v2 に移す
- [ ] 項目 4: 版を 0.1.0 に上げる。`spec-v0.1.0.md`、`tests/workspace.rs`、`CHANGELOG.md`、`bench-report.md`、チケットの同期
- [ ] 項目 5: 性能
  - [ ] BUG-0111・BUG-0112・BUG-0113 を評価し、安全で効果の大きいものは直して前後を計測する
  - [ ] 13 題材の `-O2` のベンチ (Docker のリリースビルドで `main` と交互に 3 回以上)。対 `main` の時間の比 ≤ 1.05
        (超えた題材は LLVM IR の差分 0 行か callgrind の命令数の比 ≤ 1.02 で示す)、G3 の維持、出力の一致とリーク 0
  - [ ] v2 で作り直した `Vulkan/Sys.cirka` (約 2 万行) の `cirka check` (none / use) を `main` と比べる (≤ 1.10)。
        `cirka fmt --check` の時間とピーク RSS を記録する (未決事項 32 の根拠)

## 受け入れ条件

- [ ] BUG-0080・0081・0082 の回帰テスト (legacy と v2、`verify` と `check`) で誤りが拒否され、正しい共変の忘却が通る
- [ ] 標準ライブラリ・ベンチ・主なテストが v2 で書かれて `cirka fmt --check` を通り、既定の構文が v2 になっている
- [ ] legacy の構文のテストが、legacy の明示で変わらず通る
- [ ] `cirka --version` が `CirkaLang v0.1.0` を表示し、`spec-v0.1.0.md` が `tests/workspace.rs` の検査を通る
- [ ] 13 題材のベンチのゲートと `Vulkan/Sys.cirka` のゲートを通る
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

### 項目 2: 未決事項 19・8 (Lane D)

ADR の行と §9.1 の設計判断の番号は後の文書の作業で付ける。下はその元になる決定と実装。

**未決事項 19 (確定、BUG-0072 を含む)**

- (ii) B1: v2 の `impl` の角括弧の `implicit` は、関数の `implicit` と同じく多重度 0 (種によらない)。メソッドが実行時に使う
  変数は `many n : K` と宣言する。`impl` の中では `implicit` と `erased` は同じ意味になる (`cirka fmt` は書いたとおりに残す)。
  §9.1 の設計判断 5 (「`impl` の `implicit` の多重度は legacy と同じく種による」) と設計判断 21 (`impl` の角括弧は
  `erased x : _` と書く。`implicit` と同じ意味になったので、どちらでもよい) は文書の作業で改める。
  - 実装: 名前解決 (`cirkalang-resolve` の `impl_head_v2`) が v2 のモジュールの `impl` の変数に多重度を与える
    (`rast::ImplVar::mult`、`implicit` は `Some(Zero)`)。AST の `ast::ImplVar::mult` は `implicit` では `None` のままなので、
    `cirka fmt` は `implicit` を書き戻す。推敲器 (`impl_sig`) は宣言した多重度をそのまま使う。`deriving` が宣言する変数 (種が
    ない) は両方の構文で `None` のままで、推敲器が 0 にする (従来どおり)。
  - legacy は種による規則 (spec-v0.0.6.md §1.2) のまま。種を書いた変数 (`impl {n : K} ->`) は、頭を検査した後に解けた種で
    決める: 種 (`Type`・`LType`・それで終わる関数の種)・前の変数・まだ解けないメタ変数なら 0、値の型なら ω。頭が束縛する
    変数は 0。BUG-0072 (種 `_` の変数が型でも ω になった) はこれで直した。
  - 案内: メソッドが消去された `impl` の変数を実行時に使う E0304 (「erased variable `n` is used at runtime」・「cannot match on
    the erased variable `n`」) は、変数の種が値の型なら、`impl` の構文の言葉で渡し方を案内する。v2: 「declare it
    `many n : Int` in the `impl` to pass it at run time」。legacy (頭が束縛した変数): 「declare it in the `impl` to pass it at
    run time: `impl {n : Int} -> …`」。種はソースに書いたとおり (書いていなければ推論した種を表示)。種が型の変数とほかの変数は
    従来の「give the binder multiplicity ω (the default) or 1」のまま。インスタンスを使う所が消去された変数を渡す E0304
    (「erased variable `n` is used at runtime by the instance for …」) の案内は、v2 のファイルでは「bind `n` with `many`
    (`many n : …`)」にした (legacy は従来の「bind `n` with multiplicity ω (`{ω n : ...}` for an implicit argument)」)。
  - `cirka fmt --to-v2`: legacy の `impl` が種を書いて宣言した変数は、推敲した辞書の型の多重度で書く。ω なら `many`
    (`impl {n : Int} ->` は `impl[many n : Int, …]`。`lib/cirkalang/core/Foreign.cirka` の `Eq (CArray n a)` と
    `Storable (CArray n a)` も)、0 なら `implicit` のまま。頭が束縛した変数は `erased x : _` のまま (未決事項 20)。推敲しない
    とき (`--no-sorts`、推敲の誤り) は書いた種で決める: `Type`・`LType`・それで終わる関数の種と `_` は `implicit`、ほかは
    `many`。その場合、種が型の別名の変数や値の型に解く `_` は誤って変換されるが、v2 のコンパイラが E1240・E0304 で知らせる。
  - 理由: `implicit` が関数と `impl` で違う意味になると読み違える。`impl` の変数を実行時に渡すのは稀 (ライブラリでは
    `Foreign` の 2 つだけ) なので、明示する方が読みやすい。v2 では種 `_` の変数の多重度を頭の検査まで待つ必要もない。
- (i) S0: 型変数の宣言の略記は入れない。`[implicit a]` (`erased`・`lin`・`many` も) は E1002「expected `:`, found `]`」
  (`,` が続けば「found `,`」) で、案内は書いた語で「write `implicit a : Type`, or `implicit a : _` to infer the sort」。
  提案 (suggestions) は付けない (`Type` と `_` を機械では選べない)。束縛子は種 `_` として読み続ける。理由: 略記は種の推論に
  頼るので誤りが離れた所に出る。`: _` と書けば同じことができ、書き方が 1 つになる。
- テスト: `cirkalang-elab` の `impl_variables_take_their_declared_multiplicities`・`impl_variables_of_types_are_erased`・
  `impl_variables_of_variable_sorts_are_erased`・`instances_do_not_take_types_at_run_time` (B1 に合わせて書き換えた) と
  `legacy_impl_variables_take_their_multiplicities_from_their_sorts`・`erased_impl_variables_used_at_run_time_suggest_many`
  (新規)、`cirkalang-resolve` の `v2_impls_declare_their_variables`、`cirkalang-syntax` の
  `implicit_parameters_write_their_sorts`、`cirkalang-fmt` の `passes_the_values_of_impls_at_run_time`、
  `run/v010/impl_wildcard_sort{,_v2}`、`fail/type/impl_erased_value{,_legacy}`・`impl_value_erased_v2`、
  `fail/syntax-v2/implicit_shorthand`、`fmt-to-v2/impl_vars`、`cirkalang_fmt_to_v2_passes_impl_values`。
  `cirkalang_fmt_to_v2_conversions` は `Foreign` を変換したライブラリに加え、`run/v006/impl_value`・`run/v006/storable`・
  `run/v010/impl_wildcard_sort` を変換して実行する。

**未決事項 8 (確定)**

- v2 の制約の書き方は角括弧だけ: 型の中の `[C a] -> T`、関数の `fn f[implicit a : Type, C a](x : a)`、`impl[…, C a]`、トレイトの
  親の `trait Ord[Eq a](a : Type)` (そのまま)。
- 型の中の `C a => T` は、`=>` の左が制約の形 (大文字で始まる名前 (修飾してもよい) を引数に適用したもの、またはその組) なら
  E1002「constraints are written in brackets in the v2 syntax」(ラベル「a constraint before `=>`」)。案内は書き換えた型:
  「write it in brackets: `[Show a] -> a -> String`」(組は「write them in brackets: `[Eq a, Show a] -> a -> String`」。60 字を
  超えるか複数行なら「write it in brackets: `[C a] -> T`」)。提案は `C a =>` (組と括弧を含む) を `[C a] ->` に置き換える
  正確な編集で、当てると同じ AST になる。エラーの後も instance 引数として読み続ける (`parser_v2.rs` の `arrow_expr` と
  `constraint_arrow`)。
- 小文字の `x => e`・`(x, y) => e` は従来どおり (名前解決が `\` のないラムダとして案内する)。適用していない大文字の名前
  (`A => e`) も制約とは見なさない。`impl C a => C (T a)` は従来どおり (頭の後の「expected `{`」と角括弧の案内)。
- 理由: 制約の書き方を角括弧の 1 つにする (同じことを 1 通りに書く)。v2 の `=>` はラムダと `match` の選択肢の記号なので、
  型の制約にも使うと読み違える。エラーと案内は設計判断 17 (ほかの言語や legacy の書き方への案内) と同じ形にした。§9.1 の
  設計判断 5 の「型の中でも `[implicit a : Type, Show a] -> B` と書ける」に、`C a => T` は E1002 と加える。
- `Has` を実装する E1259 の案内は `Has E es =>` を勧めていたので、v2 のファイルでは角括弧で書く: 「install a handler with
  `handle`, or add `Has E es` to the brackets of the signature (…)」。括弧の中は署名の例で、`fn f[…, Has E es]` に引数の
  `(…)` が続く (全文は `fail/effect/impl_has_v2.stderr`)。legacy は従来どおり。
- テスト: `cirkalang-syntax` の `constraints_are_written_in_brackets`、`fail/syntax-v2/constraint_arrows`
  (`cirkalang_suggestions_fix_the_errors` が提案を当てて確かめる)、`fail/effect/impl_has_v2`。

**レビューの修正 (未決事項 19・8、Unit D1)**

- BUG-0120 (新規、done): 実行時に渡す暗黙引数 (v2 の `[many k : Int]`、legacy の `{ω k : Int}`) を消去された変数から推論すると、
  TT Lint の内部エラーになっていた。B1 で `impl` の `implicit` が 0 になり、メソッドの中でも起きやすくなった。名前で使ったのと
  同じ E0304 にした (案内はインスタンスの E0304 と共通の `bind_many_help`)。型の中の `if`・`match` から推論した値
  (`W (if (b) { 1 } else { 2 }) Int`) も、分岐が 2 つ以上なら `match` する値を実行時に使うとして調べる。
- 種を `_` と書いた legacy の `impl {n : _} ->` で、種がリテラルの既定でしか解けないとき (`Val (n = 3)` の `3` の `Int`)、
  頭を検査した時点ではまだメタ変数なので多重度が 0 になり、メソッドが `n` を使うと E0304 で、案内は書いたとおりの
  `impl {n : _} -> …` を勧めていた。多重度は定義のメタ変数を解き終えた後 (`solve_pending(true)`) に決める (ω になる)。
  E0304 の案内の種は、`_` と書いたなら解けた種を示す (v2 の `impl[implicit n : _]` は「declare it `many n : Int` in the
  `impl` …」)。BUG-0072 の修正の項にも追記した。
- `--contracts=check` で、メソッドの実行時の検査が `impl` の消去された値の変数を使う E0501 の案内は、一般の「compute what it
  uses at run time」だったので、`impl` での宣言の仕方を書く: v2 は「prove it (with a condition `if` or `requires`), or pass `n`
  at run time: declare it `many n : Int` in the `impl`」、legacy は「… declare it in the `impl` (`impl {n : Int} -> …`)」。
  推敲器が `tt::Program::impl_var_decls` (メソッドごとに、先頭のラムダの位置で変数の宣言の仕方) を残し、`cirkalang-check` の
  `Walker::erased_at_runtime` が使う。
- S0 の案内: 実行時に渡す語 (`many`・`lin`) に「write `many k : Type`」を勧めると、従うと E1240 (型は実行時に渡せない)
  になるので、「write `many k : A` with the type of `k`, or `many k : _` to infer it」にした。`implicit`・`erased` は従来どおり。
- 未決事項 8 のラベル: 組の制約は「constraints before `=>`」(1 つなら従来どおり「a constraint before `=>`」)。
- `cirka fmt` の使い方の `--no-sorts` に、`impl` が種を書いて宣言した変数を書いた種で決める (種か `_` なら `implicit`
  (消去)、ほかは `many`) ことを加えた。
- Phase 1-4 で加えたテストに `-- syntax:` の見出しを付けた: `run/v010/impl_wildcard_sort` と
  `fail/type/impl_erased_value_legacy` (legacy)、`fail/syntax-v2/implicit_shorthand` と `constraint_arrows` (v2)。
  `fmt-to-v2/impl_vars` は変換の入力 (ほかの `fmt-to-v2/` と同じく見出しなし) なので付けない。
- BUG-0121 (新規、todo): `impl` の変数の種の精緻化 (`many n : refined(x : Int | x > 0)`) を、インスタンスを使う所で証明も
  検査もしない健全性の穴。未決事項 19 の前からあり、この項目の範囲外なので起票だけした。
- 回帰テスト: `cirkalang-elab` の `implicit_arguments_inferred_from_erased_variables` (新規)、
  `legacy_impl_variables_take_their_multiplicities_from_their_sorts` と `erased_impl_variables_used_at_run_time_suggest_many`
  (追加)、`cirkalang-syntax` の `implicit_parameters_write_their_sorts` と `constraints_are_written_in_brackets` (追加)、
  `fail/type/implicit_value_erased{,_legacy}`・`impl_value_inferred{,_legacy}`・`impl_wildcard_sort_help` (新規)、
  `run/v010/impl_wildcard_sort` (リテラルで解ける種)、`cirkalang-check` の
  `checks_on_erased_impl_variables_tell_how_to_pass_them` (新規)、`contracts/impl_erased{,_v2}` と
  `cirkalang_checks_tell_how_to_pass_impl_variables` (新規。v2 は `requires` の前提条件、legacy は `requires` が付ける
  引数の精緻化)。
- 中間のコミット (レビューの指摘 12): 履歴は書き換えない (rebase・reset をしない) ので、組み立てていなかった中間の
  コミットをそれぞれ Docker で組み立てて確かめた。0c88ea5 は fmt・clippy・単体テスト・`cirkalang` の統合テスト全体
  (38 passed)。624f18d は fmt・clippy・単体テスト (`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-elab`・
  `cirkalang-fmt`・`cirka`)・統合テストの `cirkalang_fmt*` と `cirkalang_type_errors` (10 passed)。f495134 は fmt・
  clippy・単体テスト (`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-fmt`・`cirka`)・統合テストの
  `cirkalang_parse*`・`cirkalang_syntax*`・`cirkalang_fmt*`・`cirkalang_suggestions_fix_the_errors`・
  `cirkalang_type_errors`・`cirkalang_json_diagnostics`・`cirkalang_packages_in_two_syntaxes` (17 passed)。e2f859f は
  コードが f014c05 と同じ (違いは文書だけ) で、f014c05 の全体の実行 (39 passed) が確かめている。0c88ea5 と 624f18d の
  間では、v2 の `impl` の `implicit` は 0 なのに、`--to-v2` が legacy の `impl {n : Int} ->` (ω) をまだ
  `implicit n : Int` (消去) と書くので、変換が意味を変える (メソッドが `n` を実行時に使えば E0304)。bisect でこの間に
  当たったら、変換の結果ではなくこの順序のためと読む。

**文書の作業で改める所 (未決事項 19・8 の確定による。上の設計判断 5・21 のほか)**

- 12-cirkalang.md の EBNF の `arrow` (`[ "->" expr | "=>" expr ]`、注「=> の左は制約 (組で複数)」): 型の中の `C a => T` は
  E1002 になる (読み続けるために instance 引数として読む) ことを注に書く。
- 同じく legacy との対応表の `impl[implicit a : K, C a] H { … }` ↔ `impl {a : K} -> C a => H where …` の行: legacy の
  `{a : K}` は種が値の型なら ω なので、v2 では `many a : K` (`implicit` は種によらず 0)。
  `impl[implicit a : Type, erased n : Nat, Show a] Show (V a n)` の行の注も B1 に合わせる。
- 設計判断 23 (「ほかの所の `x => e` は制約の矢印のままで」) と 24(e) (「ほかの所の `x => e` は制約の矢印として読まれ」):
  小文字の `x => e` は名前解決が `\` のないラムダとして案内し、型の制約の矢印 `C a => T` は E1002 になる、と改める。
- `cirka fmt --to-v2` の型変数の項 (「`impl` は `erased x : _` として宣言する」): legacy の `impl` が種を書いて宣言した変数は、
  推敲した多重度で `many` か `implicit` にする (推敲しないときは書いた種で決める) ことを加える。
