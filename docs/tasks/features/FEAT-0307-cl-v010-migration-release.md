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

### 項目 2: 未決事項 34・32 (Lane D)

ADR の行と §9.1 の設計判断の番号は後の文書の作業で付ける。下はその元になる決定と実装 (Unit D2)。

**未決事項 34 (確定): 項は構文の記法で表示する**

- 推敲した項 (TT) の表示 `tt::print_term` (再帰する表示の全体) に記法の引数 `tt::Notation` (`Legacy`・`V2`) を加えた。
  legacy の記法の表示はバイト単位で従来と同じ。v2 の記法は、v2 の構文に書き方がある形をその書き方で表示する
  (左が legacy、右が v2):
  - 洗練型 (`subsetOf A (\x => p)`): `{x : A | p}` → `refined(x : A | p)`。
  - 多重度 0・1 の明示の束縛子: `(0 x : A) -> B` → `(erased x : A) -> B`、`(1 x : A) -> B` → `(lin x : A) -> B`
    (ω は従来どおり書かない)。
  - 暗黙の束縛子は、続くものを 1 つの角括弧にまとめる: `{a : Type} -> {ω _ : Show a} -> {ω k : Int} -> {1 u : Int} -> B`
    → `[implicit a : Type, Show a, many k : Int, lin u : Int] -> B`。多重度 0 は `implicit` (v2 の `implicit` は 0)、
    1 は `lin`、ω は `many`。instance 引数 (多重度 ω で、型がトレイトの適用で、後ろが参照しない束縛子) は制約 `Show a`
    と書く。前提条件の束縛子で角括弧を閉じる。
  - 命題の等しさ: `Equal x y` → `x === y`。演算子より弱く結合するので、適用の引数・矢印の左・演算子の被演算子では括弧を
    付ける (`(x : Int) -> (y : Int) -> (x === y) -> y === x`)。
  - `let`: `let x = v in let y = w in e` → ブロック `{ let x = v; let y = w; e }` (続く `let` をまとめる)。
  - 場合分け: `case e of { P => a; … }` → `match e { P => a; … }`。v2 ではブロックと `match` は被演算子なので、括弧は
    適用の引数の位置だけ (`printInt (match b { True => 1 })`)。`match` の対象は適用と同じ優先度で表示する (演算子の
    式とラムダは括弧に入れる)。
  - 検査器の洗練の表示 (`cirkalang-check` の `refine.rs`) の真偽値の場合分け: `if c then t else f` →
    `if (c) { t } else { f }`。
  - どちらの構文も型や式に書けない表示専用の形は、v2 の記法でも legacy と同じ: 型の中の前提条件 `{requires p} -> B`
    (v2 では `requires` は関数の宣言にだけ書く。暗黙の束縛子の角括弧には混ぜない)、暗黙のラムダ `\{x} => e`、パターンの
    消去されたフィールド `C {n} x`。
  - 多重度の名前は `Mult::name_in(Notation)` (`0`・`1`・`ω`、v2 は `erased`・`lin`・`many`)。
- どの記法で表示するか (ADR-162 の案内の言葉と同じ規則):
  - 診断は、主ラベルのファイルの構文の記法 (`tt::Program::notation_of(file)`。`v2_files` による)。v2 のプログラムが
    import する legacy のモジュールの中の誤りは legacy の記法。主ラベルの位置がない (dummy の) 所はプログラムの記法。
  - プログラムの記法は、ルートのモジュール (`rp.modules` の最後。import されるモジュールはそれより前) の構文
    (`tt::Program::root_file`・`notation()`)。`--dump=tt` (`tt::print_program`。記法を選ぶなら `print_program_in`) と
    TT Lint の内部エラーはプログラムの記法なので、v2 のプログラムの `--dump=tt` では Prelude などの legacy のモジュールの
    定義も v2 の記法になる。
  - 推敲器 (`cirkalang-elab`): `show`・`show_val`・`show_unfolded` が診断の主ラベルの位置を受け取り、項を表示する診断の
    すべて (型の不一致 E1200 の expected・found とその unfolded、穴 E1211 の goal と文脈、インスタンス・制約・`Send`・
    RAII・強制子・実行時の型・`main` の型・extern の型・`rewrite`・`with`・measure など) がその位置を渡す。依存パターンの
    単一化が詰まった理由 (`match_unify`)、前提条件の違い (`precondition_differs`)、`Send` でない理由 (`send_check`) も
    位置を受け取る。
  - 検査器: 洗練の義務の表示 (`show`・`pretty`・`bool_case`) は、検査する所 (`RefineSite::span`) のファイルの記法。
    反例で展開された定義を省く判定に `match ` を加えた。
- 変わった診断 (v2 のファイルだけ。legacy は変わらない):
  - 穴 E1211 の goal と文脈: v2 は
    `goal: (lin t : Int) -> refined(m : Int | m < n) -> [implicit a : Type, Eq a] -> (x : a) -> (y : a) -> (x === y) -> Int`・
    `many n : Int`・`erased k : Int`、legacy は従来どおり
    `goal: (1 t : Int) -> {m : Int | m < n} -> {a : Type} -> {ω _ : Eq a} -> (x : a) -> (y : a) -> Equal x y -> Int`・
    `ω n : Int`・`0 k : Int` (全文は `fail/type/printed_notation_v2.stderr` と `printed_notation_legacy.stderr`)。
  - 型の不一致 E1200: v2「found `refined(m : Int | m < 10) -> (erased k : Int) -> Int`」、legacy
    「found `{m : Int | m < 10} -> (0 k : Int) -> Int`」。
  - ラムダの束縛子の多重度の不一致 E1200: v2「multiplicity mismatch: the binder has `many` but the type expects `lin`」
    (語を引用する)、legacy は従来どおり「multiplicity mismatch: the binder has ω but the type expects 1」。
  - `--contracts=check` の E0501: v2「the refinement `if (s) { a /= 0 } else { True }` cannot be checked at run time: it
    uses the erased `s`」・「the refinement `match k { Z => True; S {s01} => a > 5 }` cannot be checked at run time: it
    uses the erased `k`」、legacy は従来どおり「the refinement `if s then a /= 0 else True` …」・「the refinement
    `case k of { Z => True; S {s01} => a > 5 }` …」。
- 既存の期待出力は 1 つも変わらなかった (bless の差分は新しい 2 件だけ)。v2 のソースの期待出力が表示していた項は、
  どちらの記法でも同じ形 (`Int`・`Pair Int Int`・`Int -> Int`・`(d : Int) -> {requires d /= 0} -> Int` など) だけ
  だった。legacy の期待出力はバイト単位で同じ。
- テスト: `cirkalang-elab` の `terms_print_in_both_notations` (上の形を両方の記法で表示する単体テスト)、
  `diagnostics_print_terms_in_the_notation_of_their_files` (v2 のファイルの E1200・E1211、v2 のプログラムが import する
  legacy のモジュールの E1200 は legacy の記法、両方の構文の `print_program`)、
  `multiplicity_mismatches_are_named_in_the_notation_of_their_files`。`fail/type/printed_notation_v2`・
  `printed_notation_legacy` (新規。同じプログラムを 2 つの構文で)。`contracts/refine_erased_v2` (新規。`refine_erased`
  の v2 版) を `cirkalang_checks_cannot_use_erased_variables` に加えた。`cirkalang_dump_tt_follows_the_syntax` (新規):
  同じプログラムの `--dump=tt` が、v2 では `Main.small : refined(n : Int | n < 10) -> (erased k : Int) -> Int`・
  `Main.same : [implicit a : Type, Eq a] -> a -> a -> Int`・`Main.eqOne : (x : Int) -> (erased p : x === 1) -> Int`・
  `Main.pick = \b => \x => { let y = x + 1; match b { False => x; True => y } }`、legacy では従来の形
  (`{n : Int | n < 10} -> (0 k : Int) -> Int`・`{a : Type} -> {ω _ : Eq a} -> a -> a -> Int`・
  `(x : Int) -> (0 p : Equal x 1) -> Int`・`let y = x + 1 in case b of { False => x; True => y }`)。
- 範囲外として残したもの: 項の表示ではない、診断の文と案内に書き込んだ legacy の書き方 (E0301 の「bound with
  multiplicity ω」と「`(1 x : A)`」、「`{a : LType}`」、能力の「`(0 c : Cap FileSystem) ->`」など) は、v2 のファイルでも
  legacy のまま。BUG-0122 に起票した。

**未決事項 32 (確定): `cirka bindgen --syntax=v2` は `cirka fmt` の正規形で書く**

- `cirka-bindgen` (共通基盤) は CirkaLang の整形器に依存しない (原則 6)。CLI に整形の関数を受け取る口
  `cli::main_with_format(tool, args, lang, default, format_v2: Option<FormatV2>)`
  (`FormatV2 = fn(&str) -> Result<String, String>`) を加え、`cirka` の `main` が `cirka::format_bindgen_v2` を渡す。
  `main_with_default` と `achc bindgen` は渡さない (従来どおり)。
- 整形するのは CirkaLang の v2 の出力だけ (`-o` のファイルにも標準出力にも)。legacy と Haskell は従来どおり表示した
  ままで、`lib/cirkalang/vulkan/Vulkan/Sys.cirka` は作り直していない (`bindgen_system_headers` が legacy の出力と比べ
  続ける)。
- `cirka::format_bindgen_v2` は `cirka fmt` と同じく、コンパイラのスタック (`cirka_driver::cli::STACK_SIZE`、512 MiB) の
  スレッドで `cirkalang_fmt::format_v2` を呼ぶ。整形できない理由は最初のエラーの文と位置
  (「… (line L, column C)」)、整形器のパニックは「the formatter panicked」。
- 整形できないとき (bindgen か整形器の不具合) は、表示したままの文を書いて警告を出す。終了コードは 0 (宣言は揃っていて、
  違うのは配置だけなので):

  ```text
  warning: the declarations are written unformatted
    = note: the formatter of the v2 syntax (`cirka fmt`) cannot format them: <理由>
    = help: the declarations are complete, only their layout differs; please report it with the header
  ```

  `--error-format=json` では同じ診断を JSON で書く。
- 理由: 生成したファイルがそのまま `cirka fmt --check` を通る (整形を CI で確かめるパッケージにそのまま置ける。
  標準ライブラリの `Vulkan/Sys.cirka` を v2 で作り直す項目 3 もこの出力を使う)。整形器は正規形を 1 つに決めているので、
  bindgen が別に正規形を持つと二重になる。
- 計測: Docker のリリースビルドで、`vulkan_core.h` (VK_HEADER_VERSION 275) から
  `cirka bindgen --syntax=v2 --module=Vulkan.Sys --link=vulkan` で、整形する `cirka` と整形しない `cirka` (`main.rs` で
  フックを渡さないだけの版) を交互に 3 回ずつ (`/usr/bin/time -f '%e s %M KB'`。4 コア、ほかの処理で負荷平均 7.7〜8.9
  の中で測った):
  - 整形する: 4.35 s・2.30 s・1.95 s (中央値 2.30 s。1 回目は外れ値)、ピーク RSS 151716・151416・151852 KB。
  - 整形しない: 1.10 s・1.12 s・1.01 s (中央値 1.10 s)、ピーク RSS 87616・87072・87752 KB。
  - 整形で約 1.2 s (約 2.1 倍) と約 64 MB (RSS 約 1.7 倍) が増える。一度だけ実行する生成のコマンドなので受け入れる
    (この出力を import するプログラムの `cirka check` は約 8 s・446 MB)。
  - 出力: 整形した 30826 行 (1028489 バイト、100 桁を超える行 194)、整形しない 21649 行 (988905 バイト、100 桁を超える行
    2502)。`diff` で違う行は 17723。どちらも 3 回とも同じ。整形は長い関数の頭を引数ごとの行に、長い型の別名を 2 行に分ける。
    残る 194 行は整形器が分けられない項目: `const` 131 行と `type` 31 行 (名前と型と値だけで 100 桁を超える)、ビット
    フィールドの行末の注釈 19 行 (`bitfield0 : CUInt; -- …`、最長 1444 桁)、名前の長い列挙の定数。
  - `cirka fmt --check --syntax=v2`: 整形した出力は終了コード 0 (0.82 s・81052 KB)、整形しない出力は 1 (0.83 s・
    73164 KB)。
  - その出力を `Bindings` として import する v2 のプログラムの `cirka check` (3 回ずつ交互): 整形した 7.96・8.06・8.24 s、
    整形しない 7.51・7.78・8.26 s (中央値の比 1.04、ばらつきの中)、ピーク RSS はどちらも約 446 MB。
  - `<math.h>` (統合テストの `bindgen_system_headers`) の v2 の出力は整形しても同じ 484 行 (既に正規形)。
- テスト: `cirka-bindgen` の `v2_output_falls_back_to_the_printed_text` (渡した関数で整形する。失敗すると表示したままの
  文と上の警告。JSON でも)、`cirka` の `bindgen_v2_output_is_formatted_by_fmt` (整形する、整形済みの文は変わらない、
  整形できない文は行と列を言う)。統合テストの `bindgen_v2_output_passes_fmt_check` (新規): `tests/bindgen/gen` の v2 の
  ゴールデンがある 4 件 (`extern`・`features`・`keywords`・`names`) で、`cirka bindgen --syntax=v2 -o` が警告なしで
  書いたファイルが `cirka fmt --check --syntax=v2` を通る。`bindgen_golden` は v2 の出力を整形してから `.v2.cirka` と
  比べる。`bindgen_system_headers` はシステムのヘッダの v2 の出力を整形し、もう一度整形しても変わらないこと、legacy の
  出力と宣言が同じこと、整形した Vulkan の v2 の出力を使うプログラムの検査を確かめる。
- `.v2.cirka` のゴールデンは変わらなかった: これらの入力では bindgen の v2 の表示が既に正規形だった
  (`bindgen_v2_output_is_formatted` が確かめていたとおり)。
- 項目 3 で `Vulkan/Sys.cirka` を v2 で作り直すときは、`bindgen_system_headers` の比較 (今は legacy の出力
  `sys_opts` の表示) を、整形した v2 の出力に替える。

**確かめた実行 (Docker、Lane D)**

- e0f5d6c (未決事項 34・32): fmt・clippy・単体テスト (`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-elab`・
  `cirkalang-check`・`cirkalang-fmt`・`cirkalang-lower`・`cirka-bindgen`・`cirka`)・`scripts/build-runtime.sh`・統合テストの
  `bindgen` (10 passed) と `cirkalang` (41 passed) の全体。
- 中間のコミット 0d4c9ff (未決事項 34 だけ): e0f5d6c の checkout に未決事項 32 の差分を逆に当て、4 つのファイルが
  0d4c9ff と同じことを sha256 で確かめてから、fmt --check・clippy・単体テスト (`cirkalang-elab`・`cirkalang-check`・
  `cirka-bindgen`・`cirka`)・`bindgen` の統合テスト (9 passed)・`cirkalang` の統合テストの 6 件
  (`cirkalang_dump_tt_follows_the_syntax`・`cirkalang_checks_cannot_use_erased_variables`・`cirkalang_type_errors`・
  `cirkalang_json_diagnostics`・`cirkalang_fmt_v2_sources`・`cirkalang_contracts_modes`)。

**文書の作業で改める所 (未決事項 34・32 の確定による)**

- 12-cirkalang.md §9.1 の設計判断 27 の「表示」(洗練型は両構文で `{x : A | p}`、v2 の形は後で決める) と未決事項 34:
  項は主ラベルのファイルの構文の記法で表示し (v2 は `refined(x : A | p)` など上の一覧)、`--dump=tt` はルートのモジュールの
  構文の記法。表示専用の形 (`{requires p} ->`・`\{x} =>`・`C {n}`) は両方の記法で同じ。設計判断 25 の型の表示
  `(d : Int) -> {requires d /= 0} -> Int` はそのまま。
- 08-ffi.md の bindgen の v2 の出力 (「行を折り返さない (§9.1 の未決事項 32)」)、§9.1 の設計判断 15 と未決事項 32、
  ADR-160 の行: `cirka bindgen` は v2 を `cirka fmt` の正規形で書く (`cirka-bindgen` は整形器に依存せず、`cirka` が
  `cli::main_with_format` に整形の関数を渡す。整形できなければ表示したままの文と警告)。01-architecture.md の
  `cirka-bindgen` の行と 10-testing.md の bindgen の行 (`bindgen_v2_output_passes_fmt_check`) にも加える。
