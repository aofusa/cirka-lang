# FEAT-0306: v0.1.0 構文: 健全性の修正・AI 向けの診断・`cirka fmt --to-v2`・bindgen の v2 出力 (Phase 1-3)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303, FEAT-0305
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, [13-verification.md](../../design/13-verification.md), ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の 3 段目。Phase 1-4 で既定を v2 にし、既存のライブラリと題材を v2 へ書き換える前に、次を揃える。

- 洗練された仮引数を持つ関数を関数の値として渡すと証明義務が抜ける健全性の穴 (BUG-0074) を塞ぐ。
- コンパイラの診断を AI が読みやすくする。機械可読の JSON を出力し、ほかの言語や legacy の書き方からの誤記には書き換え例を付ける。
- 公式のフォーマッタ兼移行器を作る。`crates/cirkalang-fmt` と `cirka fmt [--check] [--to-v2] [--stdout]` で、v2 の正規の整形と
  legacy から v2 への自動変換を行う。
- `cirka bindgen` が v2 の構文で出力できるようにする。
- ネイティブの `cirka test --syntax=v2` を結合テストに含める。

Phase 1-2 のレビュー (Antigravity) の Phase 1-3 の指示に従う。

## 作業内容

- [x] 項目 1: BUG-0074 を直す。洗練された仮引数を持つ関数を、洗練のない仮引数の関数の値として使う所で、`verify` は証明義務
      (証明できなければ E0501) を、`check` は実行時の検査を作る。証明済み・洗練の一致する所には実行時の検査もクロージャも残さない。
      BUG-0076 は、修正が局所的で安全ならこの段で直す
- [x] 項目 2: 診断の強化
  - [x] `cirka-diagnostics` に構造化した JSON の出力を加える (外部クレートなし)。`cirka` と `achc` に
        `--error-format=human|json` (既定 human) を加える
  - [x] AI やほかの言語からの誤記と、legacy のモードで v2 のファイルを読んだ場合に、書き換え例の付いた案内を出す。
        §9.1 の未決事項 13・16 と Phase 1-2 で後回しにした文言を含む
- [x] 項目 3: `crates/cirkalang-fmt` と `cirka fmt`
  - [x] v2 → v2 の正規の整形 (冪等、コメントを保つ、§9.1 の正規の形、`effect` の操作の仮引数のラベルを保つ)
  - [x] legacy → v2 の変換 (`--to-v2`)。ブロックコメント・タブ、シグネチャと節から `fn` と `match`、自動で束縛した型変数の宣言、
        legacy の `requires` の意味を変えない変換
  - [x] ライブラリと実行のテストの代表を一時ディレクトリへ変換し、再整形の冪等性・`cirka check --syntax=v2`・
        `cirka run --syntax=v2` の出力の一致を確かめるテスト (ファイルの書き換えは Phase 1-4)
- [x] 項目 4: `cirka bindgen --syntax=legacy|v2` (既定 legacy)。v2 ではブロックコメントを出さない。`vulkan_core.h` の v2 の出力の
      `cirka check --syntax=v2` の時間を Docker で計測する
- [x] 項目 5: v2 の `test` 宣言を、ネイティブの `cirka test --syntax=v2` (リークの検査あり) で動かす結合テスト
- [x] FEAT-0303 と設計書 (§9.1 の未決事項、ADR) を Phase 1-3 の変更に合わせる

## 受け入れ条件

- [x] BUG-0074 の 4 つの再現 (legacy 3・v2 1) の回帰テストが `verify` と `check` の両方で通る。洗練の一致する所・証明済みの所で、
      最適化後の MIR / LLVM IR に検査が残らないことを確かめるテスト
- [x] JSON の診断がすべての項目 (`code`・`severity`・`message`・`labels` (`file`・`line`・`col`・`end_line`・`end_col`・
      `byte_start`・`byte_end`・`message`・`primary`)・`notes`・`help`) を持ち、JSON として正しいことを `cirka` と `achc` の両方で
      確かめるテスト
- [x] 誤記のパターンごとの回帰テスト (`tests/cirkalang/fail/`)
- [x] `cirka fmt` の冪等性・コメントの保持・正規の形のテストと、`--to-v2` の変換の検証テスト
- [x] `cirka bindgen --syntax=v2` の単体・結合テストと、`vulkan_core.h` の v2 の出力が `cirka check --syntax=v2` を通り、
      legacy と比べて遅くならないこと (Docker 内、リリースビルドで 3 回の計測)
- [x] ネイティブの `cirka test --syntax=v2` をリークの検査ありで動かす結合テスト
- [x] 旧構文 (legacy) のテストが変わらず通る (意図した変更は FEAT-0303 のメモと v0.1.0 の CHANGELOG の一覧に記録する)
- [x] テストを追加し、Docker 内で `scripts/ci.sh` が通る

## メモ

- 段取りは Phase 1-2 と同じ。項目ごとに次の順で進め、重いジョブ (ビルド・テスト・Docker) は同時に 1 系統だけにする。
  1. 設計の調査
  2. 実装
  3. 独立した 2 本のレビュー (読み取り専用)
  4. 修正
  5. Docker での受け入れ
- Docker の確認は、切り離して走らせたスクリプトが書く終了の印のファイルを待つ形にした (Phase 1-2 で確認役が途中で戻り、ログを
  失ったため)。
- 番号: この段とこの後の Phase 1-4 は ADR-157〜、BUG-0080〜 を使う (`main` の作業と重ならないように分けた)。
- 項目 1 (BUG-0074・BUG-0076) の実装 (12-cirkalang.md §9.1 の設計判断 27・28、ADR-157〜159):
  - 関数の値の強制子 `primCoerce` (`cirkalang-elab` の `elab/coerce.rs`)。推敲器の単一化は関数の型の仮引数・結果の洗練を
    厳密に比べる (`Ev::strict_refinements`)。`cirkalang-check` は強制子のラッパーの印を義務にし、`check` は示せなかった強制子を
    実体化して実行時に検査する。lowering は印と強制子を呼び出しなしに値にする (-O0 でも)。洗練型の表示を `{x : A | p}` に
    した。型が後で洗練型と分かるリテラルにも印を付ける。型を実行時に渡す適用は E1240 (`elab/runtime_types.rs`)。
  - テスト: `tests/cirkalang/verify/fail/refined_values.cirka` (BUG-0074 の legacy の 3 つの再現と、ラムダ・`let`・結果の
    洗練)・`refined_values_v2.cirka` (v2 の再現)、`verify/pass/refined_values.cirka`、`run/v010/refined_function_values.cirka`、
    `fail/refine/refined_function_in_data.cirka`・`literal_later_refined.cirka`、`fail/type/type_at_runtime.cirka`・
    `type_at_runtime_v2.cirka`、`run/v010/types_at_compile_time.cirka`。結合テストの
    `cirkalang_refined_values_checked_at_run_time` (`check`。4 つの再現をインタプリタとネイティブで実行し、違反で終了コード 1)
    と `cirkalang_refined_values_cost_nothing` (`off`・すべて示せた `verify`・一致する洗練で、洗練のない同じプログラムと
    -O0・-O2 の MIR・LLVM IR が同一。D12 を外すと -O0 で落ちることを確かめた)。推敲器の単体テストの
    `refinement_types_print_as_written`・`literals_get_refinements_decided_later`・`function_types_compare_refinements_exactly`・
    `agreeing_coercions_leave_nothing`・`refined_function_values_are_coerced`・`types_passed_at_runtime_are_reported` と、
    検査器の `coerced_refinements_are_obligations`。
  - Z3 に依存する期待出力 (`verify/fail/refined_values{,_v2}.stderr` の反例) はホストで記録し、Docker 内の Z3 (4.8.12) で
    bless しても差分がないこと (`cirkalang_verify` は 0 件のスキップ) を確かめた。
  - コーパスの確認: c0e4928 (項目 1 の前) と a3face5 (後) の `cirka` (dev ビルド) で、`tests/cirkalang/run/**`・`verify/pass/*`・
    `bench/**`・全ライブラリを import するプログラム (27 モジュール) を -O0・-O2 で、`contracts/*` を既定・`check`・`off` の
    それぞれで -O0・-O2 でビルドし (`--emit=llvm --dump=core,core-opt,mir,mir-opt`)、診断・終了コード・Core・MIR・LLVM IR を
    比べた。`fail/**`・`verify/fail/**` は `cirka check` の診断と終了コードを比べた (Z3 はホストの 4.8.12)。比べる前に、
    リポジトリのパス・Core の使われない `Prelude.primCoerce` の定義・Core の局所名の番号 (定義ごとに出現順に振り直す) を
    正規化し、TT のダンプ (洗練型の表示が変わった) は比べない。結果: 検査 142 件はすべて同じ。ビルド 360 件のうち 186 件は同一、
    108 件は Core のダンプだけが `primRefine` の呼び出しの分だけ違い (MIR・LLVM IR は同一)、54 件は -O0 で MIR・LLVM IR から
    `primRefine` の呼び出しがなくなった (意図した変更)。残る 12 件はどれも -O2 で、8 件は最適化後の Core に恒等関数を展開した
    跡 (自明な `let`・束縛名) が残らなくなっただけ (MIR・LLVM IR は同一)。4 件 (`run/v006/string_views`・`run/v007/string_bytes`・
    `run/v007/string_search_paths`・`run/v010/forward_refs` (v2)) は MIR・LLVM IR が変わった。簡約器が恒等関数の呼び出しを
    展開する前の形で判断しなくなったため: `forward_refs` は事後条件を持つ定数 `seven` を CAF を経ずに `7` として出力し、
    `string_views`・`string_search_paths` は箱にした定数の CAF が減る (確保 45→40・71→68) 一方で `Data.String.slice` などの
    インライン展開が変わり、`dup` が増えた (9→15・9→19)。`string_bytes` は分岐の形だけ。`bench/` の -O2 の MIR・LLVM IR は
    すべて同一。追加したテスト (ビルド 30 件・検査 6 件) は比べる相手がない。
  - レビューの修正の後 (2a603e0 のコード) に、同じ方法で c0e4928 と比べ直した: 検査 142 件はすべて同じ。ビルド 360 件のうち
    182 件は同一、107 件は Core のダンプの `primRefine` だけ、54 件は -O0 の `primRefine` (意図した変更)、残る 17 件のうち
    12 件は上と同じもの (-O2 の Core だけの 8 件と、MIR・LLVM IR の変わる 4 件)、5 件はレビューで入力を変えた
    `contracts/refine_erased.cirka` (c0e4928 の入力を新しい `cirka` でビルドすると、4 件は同一、1 件は Core の `primRefine`
    だけ、1 件は -O0 の `primRefine`)。レビューの修正は、既存のコーパスの結果を何も変えなかった。追加したテスト (ビルド 54 件・
    検査 12 件) は比べる相手がない。
  - コンパイル時間: 全ライブラリを import するプログラムの `cirka check` (dev ビルド、ホスト、前後を交互に 5 回ずつの最小):
    前 9.88 s、後 9.91 s (+0.3%。中央値は 10.03 s と 10.13 s)。レビューの修正の後: 前 9.98 s、後 9.80 s (-1.8%)。ほかの
    プロセスが CPU を 1 つ使っていて揺れが大きく、もう 1 回の 5 回ずつでは前 10.77 s、後 11.14 s (+3.5%) で、差は揺れの中。
  - 直さずに起票したもの: BUG-0080 (データ型と `IO` の引数の中の洗練が比べられない)、BUG-0081 (トレイトで多相な関数を
    洗練型で具体化すると結果も洗練されたものとして扱われる)。§9.1 の未決事項 27〜29。
- 項目 1 のレビュー (独立した 2 本) と修正: 指摘はすべて再現でき、どれも実在した。それぞれ回帰テストを付けて直した。
  - 健全性の穴: 強制子の計画の深さが 1 つずれ、前の仮引数を名で挙げる洗練 (`Data.Array.index`・legacy の `requires`) が
    別の変数を指した (946b1a6)。洗練された既定を待つ型の変数に照合した型の分からない値 (`map (divNZ 10) [5 - 5]` の `5 - 5`・
    `sum [1, -1]`) が型の変数を洗練型に解き、`-`・`sum` の結果が洗練されたものとして信じられて (BUG-0081 の仕組み)、`check`
    でも検査なしに 0 で割った (項目 1 の前は E0501)。遅れた値として基の型で照合して印にし、既定を与える時にトレイトの制約を
    持つ型の変数には基の型を既定にした (7b1cd19)。厳密な単一化が片側だけの型の別名を展開して、`List (nz -> Int)` の所に
    `List ({d : Int | d /= 0} -> Int)` を渡せた (69f1cc8)。これは決定 10 (別名は展開して比べる) から外れる: 別名で書いた洗練は
    値の照合で見えないので (BUG-0082)、展開すると穴になる。片側だけの別名は保守的な E1200 にし、注と案内を付けた。
  - 内部エラー: 評価が浅い所に写した強制子の仮の項 (「coercion N unknown here」。de3871c)、実行時の `let` の型・`case` で
    照合する型 (Core Lint。項目 1 の前から。2a603e0、BUG-0076)。
  - 誤った E1200: 期待する型の洗練を忘れるだけのラムダの注釈 (e24bc86)、洗練された既定を待つ型の変数へのリテラルの
    パターン (7b1cd19)。型の変数の所 (`pure (divNZ 10)`) で変換を約束していた E1200 の案内を直した (e24bc86)。
  - テストのなかった経路のテストを足した (6e39c8a)。Z3 に依存する期待出力 (`verify/fail/refined_values{,_dependent}`・
    `late_values`) は Docker の Z3 で bless しても差分がなかった。
  - 392994a のコミットメッセージの「-O2 code is unchanged」は誤り (コーパスの 4 件で -O2 の MIR・LLVM IR が変わった。上の
    コーパスの確認)。履歴は書き換えない。
  - 起票: BUG-0082 (型の別名で書いた洗練型は照合も仮定もされない。critical: `xs : List nz; xs = [0]` を
    `List {d : Int | d /= 0}` として渡すと `check` でも 0 で割る。項目 1 の前から)、BUG-0083 (`(\x => 1) 5` が「expected `Int`, found
    `Int`」の E1200。minor、項目 1 の前から)。§9.1 の未決事項 30 (トレイトの制約のある型の変数の既定)・31 (型の別名)。
  - テスト: `verify/fail/refined_values_dependent`・`late_values`、`fail/refine/late_values{,_v2}`・`refined_function_alias`、
    `fail/type/type_bound_at_runtime`、`run/v010/coercion_copies`・`lambda_param_refinements`・`refined_default_pattern`、
    `contracts/refined_values_check_dependent`・`late_values_check`・`refined_values_check_results` (`check` の結合テストで、
    インタプリタとネイティブ)、推敲器の単体テスト `coercion_wrappers_refer_to_their_own_binders`・
    `copied_coercions_get_their_own_wrappers`・`late_values_are_checked_at_the_base_type`。
- 項目 1 の Docker での受け入れ: レビューの修正の後の 54966a2 で `scripts/ci.sh` が通った (Docker のイメージの Z3 4.8.12・
  LLVM 23。`test result` の合計で 790 件が成功、失敗 0、無視 4。リークの報告なし。所要 1 時間 24 分)。
- 項目 4・5 (`cirka bindgen --syntax=legacy|v2`、ネイティブの `cirka test --syntax=v2`) の実装 (ADR-160、08-ffi.md §6、
  12-cirkalang.md §9.1 の未決事項 15 を確定、32・33 を追加):
  - 共通の `cirka-bindgen` は自前の `Syntax` (`Options.syntax`) と `cli::main_with_default` を持ち、`cirka` は既定の構文を
    `cirka::bindgen_syntax` (`Syntax::DEFAULT`) で渡す。`achc bindgen --syntax=…` は使い方の誤り (終了コード 2)。1 つの
    プリンタが両構文を書き、legacy の出力は BUG-0084 で直した場合のほかは変わらない (既存の gen の期待出力と、ホストで
    生成し直した `vulkan_core.h`・`math.h` のモジュールがバイト単位で同じ)。字句解析器の予約語の一覧 `Kw::ALL`
    (cirkalang-syntax) を加えた (項目 3 の `is_v2_keyword` は、これと `Kw::from_str_v2` から作れる)。
  - BUG-0084 (legacy の出力がコンパイルできない名前と型) を直した (legacy にも及ぶ変更は FEAT-0303 のメモ)。BUG-0085
    (extern の構造体のフィールドの E1101 が 5 回) は起票だけで、項目 2 で直す。
  - テスト: cirka-bindgen の単体テスト `legacy_items`・`v2_items`・`unsupported_types_are_line_comments`・`empty_block`・
    `field_names_are_unique`・`variadic_function_types_are_code_pointers`・`names_and_types`・`arguments`、cirkalang-syntax の
    `all_keywords_are_listed`、cirka の `bindgen_follows_the_default_syntax`。`tests/bindgen.rs` の `bindgen_golden` (v2 の
    出力を `cirka check --syntax=v2 --extern-items=all` で確かめ、`*.v2.cirka` と比べ、legacy の出力と同じ AST になる。
    名前の違う `keywords.h` を除く)・`bindgen_cli_syntax`・`bindgen_reserves_every_keyword`・
    `same_declarations_compares_the_asts`・`bindgen_run` (`run/{cmath,shapes,vulkan}/Main.v2.cirka`)・
    `bindgen_system_headers` (v2 の出力の宣言が legacy と同じで、Vulkan は v2 でも検査する)。新しい gen のケース
    `gen/keywords.h`。`tests/driver.rs` の `cirka_source_tests` は `-- syntax:`・`-- flags:` のヘッダを渡し、`v2/` の双子の
    規則 (`twin_agrees`。双子のないものは `-- v2-only:`) と v2 のパッケージ `new-lib` のネイティブの実行を加えた
    (`v2_test_twins_are_checked`)。新しい題材は `tests/cirkalang/test/leak.cirka` と
    `v2/{digits,caps,effects,no_main,leak,memory,contracts}.cirka`。
  - リークの検査 (項目 5): どのテストも `CIRKA_LEAK_CHECK=1` の個別のプロセスで動く。`leak`・`v2/leak` は解放しない
    コールバックのテストだけが `cirka: 1 objects leaked` で失敗し (終了コード 1、意図どおり)、ほかの題材と `new-lib` には
    リークの報告がない。v2 の双子は legacy と同じ出力・終了コード。`v2/contracts` (`--contracts=check`) は破った事前条件の
    2 つのテストだけが失敗する。
  - ホストでの計測 (dev ビルド、libclang 18、Docker のイメージから写した Vulkan のヘッダ): `--module=Vulkan.Sys
    --link=vulkan` で生成した `vulkan_core.h` の v2 の出力は 21,649 行・988,873 バイト (legacy は 20,392 行・982,044 バイトで、
    `Vulkan/Sys.cirka` と 1 行目のほかは同じ)。ブロックコメント・タブ・表せない型の注はなく、100 桁を超える行は 2,502
    (legacy は 2,488。§9.1 の未決事項 32)。最後の `bindgen_system_headers` の時間 (かっこ内はコンパイラのスレッドの
    CPU 時間で、上限は 30 s。ほかのプロセスが CPU を 2 つ近く使っていた): legacy の検査 11.82 s (11.65 s)・-O2 9.19 s
    (8.89 s)・v2 の検査 10.23 s (10.17 s)。前の 2 回の legacy / v2 の検査は 12.61 s / 7.42 s と 13.92 s / 11.18 s で、揺れが
    大きいので比は Docker のゲートで測る。AST 全体 (`print::structure`) の比較は Vulkan で 17 s かかったので、システムの
    ヘッダは宣言の表示 (`print::print_module`、0.75〜0.83 s) で比べる (gen のケースは AST 全体)。
  - ホストでも、Docker のイメージから写したヘッダ (`CPATH`) と Vulkan のローダへのリンク (`LIBRARY_PATH`) を与えると、
    `bindgen_run` の 5 件はどれも飛ばされずに通った (Vulkan の v2 の題材も -O0・-O2 で `Main.cirka.stdout` と同じ出力)。
  - Docker のゲート (両構文で生成した `Vulkan.Sys` を使う 2 つのプログラム、none (import だけ) と use
    (`VULKAN_MAIN`) の `cirka check` をリリースビルドで 3 回ずつ交互に測る。v2 の中央値が legacy の 1.10 倍以下かつ 5.0 s 以下。
    FEAT-0255 の基準は none 1.99 s・use 2.69 s) の結果は、下のレビューの修正の後に記録した。Docker での `--test driver` は
    受け入れの段で走らせる。
- 項目 4・5 のレビュー (独立した 2 本) と修正: 指摘 5 件 (うち 2 件は同じ、予約語の一覧の検査) はどれも再現でき、実在した。
  それぞれ回帰テストを付けて直し、ホストの試験の失敗も直した。
  - 予約語の一覧の漏れの検査 `all_keywords_are_listed` は `Kw::ALL` の長さを `BorrowIO` の位置と比べたので、`BorrowIO` の後に
    足して位置を与えた予約語は `Kw::ALL` になくても通った (`bindgen_reserves_every_keyword` も `Kw::ALL` しか見ない)。型 `Kw`・
    `Kw::ALL`・`Kw::name`・字句解析器の表を 1 つの表 `keywords!` から作り、`Kw::ALL` の外に予約語がありえないようにした
    (7a7808b)。991334c のコミットメッセージと ADR-160 の「`Kw::ALL` と比べる試験で保つ」は 7a7808b の前は成り立っていなかった
    (履歴は書き換えない)。08-ffi.md が `rewrite` (両構文の予約語) を将来の予約語と書いていた誤りも直した。
  - `achc bindgen --syntax=bogus` が、aCHC が受け付けない `--syntax=legacy`・`--syntax=v2` を勧めた。`--syntax=` の値は道具の側で
    確かめ、aCHC はどの値も同じ使い方の誤り (終了コード 2) にする (8e7c75f)。
  - 閉じた BUG-0084 の期待される動作 (どの C の名前でもコンパイルできる) に反して、`$` (clang が許す GNU 拡張)・ASCII 以外の
    文字の C の名前と、関数ポインタの型の `dyn_T`・`wrap_T` と同じ名前の C の関数で、両構文の出力がコンパイルできなかった
    (項目 4 の前から)。期待される動作を狭めずに直した (0a9b4ba)。調べる中で見つけた、先頭の `_` の後が数字の型・定数の名前
    (E1001) と、構造体・共用体・列挙の構成子 `MkT` と重なる型・定数・列挙定数 (E1103) も同じコミットで直した。aCHC の出力の
    同じ名前の不具合は BUG-0087 に起票した (起票だけ)。
  - ホストの試験の失敗 (`tests/bindgen.rs` の 4 件、「cannot load libclang」) は環境の問題として報告されたが、`CIRKA_LLVM_VERSION`
    (`.env.sample` の 23) の LLVM がない所で、bindgen が組み込みヘッダに使う `CIRKA_CLANG` の LLVM の libclang を探さない不具合
    だった。BUG-0086 として直した (59ca14d)。`CIRKA_LLVM_VERSION`・`CIRKA_LIBCLANG` を与えないホスト (LLVM 18) で
    `--test bindgen` の 7 件が通る。
  - 追加・変更したテスト: cirka-bindgen の単体テスト `names_outside_cirkalang`・`made_names_miss_the_c_names`・
    `clang::tests::libclang_candidates`・`cli::tests::arguments` (変更)、cirkalang-syntax の `all_keywords_are_listed` (書き直し)、
    `tests/bindgen.rs` の `bindgen_finds_the_libclang_of_cirka_clang`・`bindgen_cli_syntax` (aCHC の `--syntax=bogus` を加えた)、
    gen のケース `names.h` (`.cirka`・`.v2.cirka`。`// achc: BUG-0087` のヘッダで `.hs` を作らない)。修正の前の `cirka` の
    `names.h` の出力は、両構文で `cirka check --extern-items=all` が E1001・E1002・E1103・E1108 で失敗する。
  - `vulkan_core.h` から両構文で生成し直したモジュールは修正の前とバイト単位で同じ (ヘッダのパスを書く 1 行目を除く。ホストの
    libclang 18)。legacy は `lib/cirkalang/vulkan/Vulkan/Sys.cirka` と同じなので lib は変えていない。ほかの gen の期待出力も
    変わらない。
- 項目 4 の Docker のゲート (0a9b4ba、リリースビルド、Vulkan のヘッダは VK_HEADER_VERSION 275): 2 回とも、正しさの検査
  (両構文の生成、legacy の出力 = `lib/cirkalang/vulkan/Vulkan/Sys.cirka` (1 行目を除く)、v2 の出力にブロックコメント・タブなし、
  4 つのプログラムの検査、両構文の名前解決の結果 (`--dump=rn`) が同じバイト列 (none 9,525,365・use 9,526,480 バイト)、
  `--extern-items=all` の検査 (legacy 44.7 s・v2 45.2 s、2 回目 41.5 s・46.9 s)) と v2 / legacy の比は通り、v2 の中央値が
  5.0 s を超えて GATE FAIL。legacy も同じだけ遅い。最大 RSS はどれも 435〜436 MB。中央値 (最小〜最大、幅 = 最大 - 最小 と
  中央値に対する割合) と v2 / legacy の比:
  - 1 回目: none は legacy 7.406 s (7.178〜7.414、0.236 s・3.2%)・v2 7.779 s (6.824〜8.090、1.266 s・16.3%)、比 1.050。
    use は legacy 10.811 s (9.428〜11.535、2.107 s・19.5%)・v2 9.312 s (8.453〜10.646、2.193 s・23.6%)、比 0.861。
    FEAT-0255 の基準 (none 1.99 s・use 2.69 s) との差は、legacy +272.2%・+301.9%、v2 +290.9%・+246.2%。
  - 2 回目 (1 回目が時間だけで落ち、幅が揺れを示したので、コードを変えずにもう 1 回): none は legacy 7.565 s
    (7.405〜8.936、1.531 s・20.2%)・v2 8.258 s (6.374〜8.953、2.579 s・31.2%)、比 1.092。use は legacy 10.880 s
    (10.092〜11.804、1.712 s・15.7%)・v2 10.582 s (10.008〜10.600、0.592 s・5.6%)、比 0.973。基準との差は、legacy
    +280.2%・+304.5%、v2 +315.0%・+293.4%。
  - 計測の直後とその後のホストの試験の間、ホスト (Intel Core i5-3320M、2 コア 4 スレッド) の 4 つの CPU はどれも最低の
    1.2 GHz (最大 3.3 GHz、governor は schedutil。負荷をかけても上がらず、熱による抑制の回数は 0) で動き、別の VM (qemu) が
    CPU 時間の 4〜5 割 (`vmstat` の guest) を使っていた (load average 3.7〜5.6)。
    `--time-passes` の内訳は、FEAT-0255 の基準と同じ段の比で 3〜5 倍 (none の構文解析と名前解決 3.6〜4.5 s、基準 1.19 s)。
    legacy の出力は lib と同じで、legacy も同じだけ遅いので、5.0 s の超過は v2 の出力によるものではない (同じ条件で交互に
    測った v2 / legacy は 2 回とも 1.10 以下)。基準との 3〜5 倍の差の多くは CPU の周波数 (最大の 36%) とほかの VM の負荷に
    よると見るが、FEAT-0255 の後のコンパイラの変更による遅れがないことは、この計測では確かめていない (同じ環境で前の版と
    比べていない)。コードは変えていない。
  - `docker-p13.sh` の `script` のモードでは、コンテナの `/scripts` が空 (Docker からスクラッチのディレクトリが見えない) で
    スクリプトがなく終了コード 127 になった。同じスクリプトを変えずに `cmd` のモードで渡して (base64) 2 回走らせた。
- 項目 4・5 のレビューの修正の後のホストの試験 (bd3551b、LLVM 18、`CIRKA_LLVM_VERSION`・`CIRKA_LIBCLANG` を与えない): 単体テスト
  (cirkalang-syntax 42・cirka-bindgen 17・cirka 11 件) と `--test workspace --test bindgen --test driver --test cirkalang`
  (4・7・7・28 件) が通った (Vulkan のヘッダ・libopenblas・glslc が要るケースはスキップ)。項目 5 のリークの検査:
  `cirka_source_tests` の 12 件 (legacy 5・v2 7) はどれも `CIRKA_LEAK_CHECK=1` で、期待どおりの報告と終了コードになった。
  リークの報告は `leak`・`v2/leak` の解放しないコールバックのテストの `cirka: leaked object #4 kind=1 tag=1 size=16`・
  `cirka: 1 objects leaked` (意図どおりの失敗、終了コード 1) だけで、ほかの題材と v2 のパッケージ `new-lib` (2 件) には
  リークの報告がない。
- 項目 4・5 の Docker での受け入れ (3ec068c、`docker-p13.sh accept`、Vulkan のヘッダと libvulkan がある): fmt・clippy・
  Phase 1-3 のクレートの単体テスト・`scripts/build-runtime.sh`・`--test workspace --test cirkalang --test bindgen --test driver`
  (4・28・7・7 件) が通った。スキップはない (`[bindgen-gen] 5 passed`・`[bindgen-run] 5 passed`・`[cirka-test] 12 passed`・
  `[driver-core] 36 passed`、どれも `0 skipped`)。項目 5 の `cirka_source_tests` の 12 件 (legacy 5・v2 7) は
  `CIRKA_LEAK_CHECK=1` で、期待どおりの報告と終了コードになった。`bindgen_system_headers` (デバッグビルド) の Vulkan の出力は
  検査 36.80 s (CPU 時間 14.16 s)・`-O2` 31.07 s (12.58 s)・v2 の検査 30.63 s (12.23 s) で、どれも CPU 時間の上限 30 s の内。
- 項目 4 の Docker のゲートを HEAD (3ec068c。0a9b4ba の後はドキュメントだけの変更で、リリースビルドは作り直されない) で
  2 回走らせ直した。コードは変えていない。
  - `docker-p13.sh 3ec068c script … bindgen-v2-gate.sh` の終了コード 127 (`/scripts/bindgen-v2-gate.sh` がない) は環境の問題で、
    コードとは関係しない。このマシンの Docker は snap のパッケージ (docker 29.10.0) で、snap からは `/tmp` が snap 専用の
    `/tmp` に見える。`/tmp` の下のスクラッチのディレクトリを `-v` でマウントすると、Docker はその専用の `/tmp` に空の
    ディレクトリを作ってマウントするので、`/scripts` はいつも空になる (`/home` の下のチェックアウトとターゲットのマウントは
    見える)。上の 0a9b4ba の 2 回と同じく、同じスクリプトを変えずに `cmd` のモードで渡して (base64) 走らせた。
  - 2 回とも正しさの検査は通った: 両構文の生成 (legacy 20,392 行・982,077 バイト、v2 21,649 行・988,906 バイト。100 桁を
    超える行は 2,488・2,502 行。生成の時間は legacy 1.9・1.7 s、v2 1.3・1.8 s)、legacy の出力 =
    `lib/cirkalang/vulkan/Vulkan/Sys.cirka` (1 行目を除く)、v2 の出力にブロックコメント・タブなし、4 つのプログラムの検査、
    `--dump=rn` が同じバイト列 (none 9,525,365・use 9,526,480 バイト)、`--extern-items=all` の検査 (legacy 49.2 s・v2 48.6 s、
    2 回目 48.1 s・49.8 s)。v2 / legacy の比も通り、v2 の中央値が 5.0 s を超えて (時間だけで) GATE FAIL。最大 RSS はどれも
    435〜436 MB。
    - 1 回目: none は legacy 8.514 s (8.455〜8.590、0.135 s・1.6%)・v2 8.679 s (7.834〜8.805、0.971 s・11.2%)、比 1.019。
      use は legacy 11.727 s (11.465〜11.826、0.361 s・3.1%)・v2 11.658 s (11.649〜11.794、0.145 s・1.2%)、比 0.994。
      FEAT-0255 の基準 (none 1.99 s・use 2.69 s) との差は、legacy +327.8%・+335.9%、v2 +336.1%・+333.4%。
    - 2 回目 (1 回目が時間だけで落ち、v2 の none の幅 11.2% が揺れを示したので、コードを変えずにもう 1 回): none は legacy
      7.838 s (7.319〜8.616、1.297 s・16.5%)・v2 8.558 s (6.297〜9.019、2.722 s・31.8%)、比 1.092。use は legacy 12.142 s
      (7.862〜12.157、4.295 s・35.4%)・v2 11.610 s (7.906〜11.835、3.929 s・33.8%)、比 0.956 (1 巡目の 4 つがどれも速く、
      ほかの VM の負荷が一時下がっていた)。基準との差は、legacy +293.9%・+351.4%、v2 +330.1%・+331.6%。
  - 同じ環境で前の版と比べた (上の 0a9b4ba の記録で確かめていなかった点): Docker でビルドした 3 つのリリースビルド、
    2026-11-19 の main (a195419 の頃。FEAT-0255 の基準の 3 日後)・2026-12-09 の main (cf03812 の頃。このブランチの分岐 450da00
    の前)・このブランチ (0a9b4ba。3ec068c とコードは同じ) で、ゲートの legacy の none・use の `cirka check --time-passes` を、
    それぞれの版の標準ライブラリ (`CIRKA_LIB_DIR`) と 3 つの版でバイト単位で同じ `Vulkan.Sys` で、ホストで交互に 5 回ずつ
    測った (慣らしの 1 回の後)。中央値 (最小〜最大) の経過時間と CPU 時間 (user + sys):

    | 版 | none の経過 | none の CPU | use の経過 | use の CPU |
    |----|-------------|-------------|------------|------------|
    | 2026-11-19 の main | 8.48 s (7.46〜8.78) | 8.32 s | 11.96 s (11.82〜12.21) | 11.81 s |
    | 2026-12-09 の main | 8.64 s (8.30〜8.72) | 8.30 s | 11.97 s (10.93〜12.47) | 11.78 s |
    | このブランチ | 8.87 s (8.66〜8.98) | 8.63 s | 11.85 s (9.35〜12.79) | 11.65 s |

    FEAT-0255 の基準の 3 日後の版も、いまのこのマシンでは基準の 4 倍以上かかる。基準との差はマシンの状態 (4 つの CPU が
    最低の 1.2 GHz のまま。別の VM (qemu) が CPU 時間の 5〜9 割 (`vmstat` の guest) を使う) によるもので、コンパイラの
    遅れではない。このブランチは 2026-12-09 の main と比べて、none で経過 +2.7%・CPU 時間 +4.0%、use で経過 -1.0%・
    CPU 時間 -1.1%。
  - v2 / legacy を、同じリリースビルド (このブランチ) と、ゲートが生成した 2 つのモジュール・4 つのプログラムで、ホストで
    8 巡測った (巡ごとに legacy と v2 の順を入れ替える ABBA。慣らしの 1 回の後)。中央値の比は、none で経過 1.030・
    CPU 時間 1.009、use で経過 1.010・CPU 時間 1.005 (CPU 時間の中央値は none の legacy 8.685 s・v2 8.760 s、use の
    legacy 11.915 s・v2 11.975 s)。ゲートの 3 回の中央値の比の幅 (4 回で none 1.019〜1.092、use 0.861〜0.994) は負荷による
    揺れで、v2 の出力の検査は legacy より遅くない (受け入れ条件)。
  - 5.0 s の上限は、このマシンの今の状態ではどの版も超えるので、この環境ではゲートは通らない (時間の上限だけ)。
- 項目 4 のゲートを fb24720 (0a9b4ba とコードは同じ) で、スクリプトを変えずに `cmd` のモード (base64) でもう 1 回走らせた。
  `script` のモードの 2 回 (3ec068c・fb24720) は、どちらも `/scripts/bindgen-v2-gate.sh` がなく終了コード 127 だった。
  - コンテナの中の `/scripts` は空のディレクトリ (root の所有、2026-12-10 23:14 に作られたもの) で、上に書いた snap の Docker の
    `/tmp` の分離を直接確かめた。スクラッチが `/tmp` の下にある限り、このマシンでは `script` のモードは使えない。
  - 今回はほかの VM が止まっていた (計測の間の `vmstat` の guest は 0%)。CPU は 4 つとも 1.2 GHz のまま。
  - 正しさの検査はすべて通った: 両構文の生成 (legacy 0.98 s・v2 0.93 s)、legacy の出力 = lib (1 行目を除く)、v2 の出力に
    ブロックコメント・タブなし、4 つのプログラムの検査、`--dump=rn` が同じバイト列、`--extern-items=all` (legacy 27.4 s・
    v2 27.5 s)。最大 RSS は 435 MB。
  - none は legacy 5.052 s (4.977〜5.107、0.130 s・2.6%)・v2 5.040 s (5.009〜5.058、0.049 s・1.0%)、比 0.998。use は
    legacy 6.953 s (6.884〜7.224、0.340 s・4.9%)・v2 6.873 s (6.863〜6.996、0.133 s・1.9%)、比 0.988。幅は 1〜5% と小さく、
    比は受け入れ条件を満たす。FEAT-0255 の基準との差は legacy +153.9%・+158.5%、v2 +153.3%・+155.5%。GATE FAIL は v2 の
    中央値が 5.0 s を超えたこと (none は 0.040 s の超過、use は 6.873 s) だけによる。
  - 基準との比 (none 2.54 倍・use 2.58 倍) は、クロックの比の間にある (基準を測った時のクロックは記録にない。定格 2.6 GHz
    なら 2.17 倍、最大 3.3 GHz なら 2.75 倍)。段ごとの比も 2.3〜3.2 倍 (none で構文解析と名前解決 1.19 → 2.80 s・
    エラボレーション 0.39 → 1.23 s・Core への変換 0.22 → 0.62 s、use で 1.12 → 2.74 s・0.78 → 2.29 s・0.30 → 0.86 s)。
    前の 4 回の none 7.4〜8.7 s との差は、ほかの VM の負荷による。クロックが 1.2 GHz のままでは、use (基準 2.69 s) は
    定格のクロックで見積もっても 5.8 s で、5.0 s の上限の内に入りえない。上限の超過は環境によるもので、コードは変えていない。
- 項目 4・5 の Docker での受け入れの結論: fb24720 のゲート (ほかの VM が止まっていた回) で、正しさの検査はすべて通り、
  v2 / legacy の比は none 0.998・use 0.988 (3 回の中央値。幅 1〜5%) で、v2 の出力の検査は legacy より遅くない。5.0 s の上限は
  ゲートの目安として置いたもので、CPU が 1.2 GHz のままのこのマシンではどの版も超える (上の同じ環境での前の版との比較)。
  受け入れ (f5def4e、`docker-p13.sh accept`) はスキップなしで通った。ゲートは Phase 1-3 の最後のコミットでもう一度走らせ、
  同じ実行の中で前の版のリリースビルドとも比べる。
- 項目 2 (構造化された診断と書き換えの案内) の実装 (ADR-161〜164、12-cirkalang.md §9.1 設計判断 29。未決事項 11・13・16 を確定、
  34 を追加): 48e3ebc・971dcba・6a3464c・5061f1d (JSON)、5ce7b9c (E1011)、e7b8f77 (パーサ)、23bb628 (名前解決)、e9b5d03
  (BUG-0085)、15cfeb3 (推敲・検査)、690c1da (BUG-0083)、8c6fbb9・b176c81 (推敲)、57253c3 (設計書)。
  - 案内は指すファイルの構文で書き (`rast::Module::syntax`・`tt::Program::v2_files`)、受け付けるプログラムは変えない。引用は
    1 行 60 文字以下のソース、それ以外は `…` の雛形。`(x y : A) -> B` の検出は `(f a : T) -> B` という注釈も拒む (`f a -> B`
    と書ける。ADR-162)。洗練型の v2 の表示 `refined(x : A | p)` は表示の全体に構文を渡す必要があり、局所的でないので見送った
    (未決事項 34)。
  - 書き誤りと試験 (`tests/cirkalang/fail/` の下):

    | 書き誤り | 段 | 試験 |
    |---|---|---|
    | `f(x, y)`・`zero()` | 推敲 (両構文) | `type/call_tuple_v2`・`type/call_tuple` (成分が型のもの・事前条件のある関数のものを含む) |
    | `::` / `:` | パーサ | `syntax-v2/colons` |
    | `->` / `=>`、`\|x\| e` | パーサ | `syntax-v2/arrows` |
    | 型・述語の中の `=`、`===` の比較と連鎖 | パーサ | `syntax-v2/predicate_equals`・`syntax-v2/equality` |
    | `ω` | 字句 | `syntax-v2/omega` (提案 `many` は多重度の置ける所だけ) |
    | タブ | 字句 | `syntax-v2/tabs` (提案なし。`cirka fmt --to-v2` が展開する) |
    | 局所の `where` | パーサ | `syntax-v2/local_where` |
    | `/* */`・`{- -}`・`//`、`/*`・`*/` の予約 | 字句の後の段・パーサ | `syntax-v2/block_comments`・`syntax-v2/reserved_markers` |
    | `&x`・`&mut x`・`!b`・`!f x`・`Vec<T>` | パーサ | `syntax-v2/rust_forms` |
    | `let mut` | パーサ | `syntax-v2/other_languages` (FEAT-0304 の試験) |
    | `return`・`x: i32` (何度使っても)・`len`・`!=`・`f &xs` (`x & 1` には案内なし) など | 名前解決 | `resolve-v2/rust_names` |
    | `ensures (result …)` (ラムダの中の使用・適用された関数を含む)・`ensures ((r : R) => p)`・`ensures` の外の `x => e` | パーサ・名前解決 | `syntax-v2/ensures_forms`・`resolve-v2/ensures_result` |
    | `fn put, replace(…)`・`(x y : A)` (多重度を保つ) | パーサ | `syntax-v2/multi_names` |
    | `trait`・`effect` の足りない `;` | パーサ | `syntax-v2/missing_semi_blocks` |
    | 閉じない `extern` | パーサ | `syntax-v2/unclosed_extern` |
    | 予約語の名前 | パーサ | `syntax-v2/keyword_names` |
    | 構文のモードの違うファイル (E1011) | パーサ | `syntax-mode/*`・`syntax-v2/legacy_forms`・`packages/wrong_syntax` (依存するパッケージ) |
    | E0502 の v2 の案内 | 検査 | `total/non_terminating_v2` |
    | `match`・`do` のパターンの欠けた場合 (E1230) と `partial` | 推敲 | `type/match_partial_v2`・`type/match_tuple_missing`・`type/do_pattern_missing` |
    | フィールドの形の構築子の型変数 (E1101) | 名前解決 | `resolve-v2/short_constructors` |
    | 事前条件のある関数の値 (E1200) | 推敲 | `refine/precondition_{partial,value,types}_v2` |
    | 表示が同じ二つの型の注 (BUG-0083) | 推敲 | `type/printed_alike`・`type/printed_alike_v2` |
    | 同じ診断の繰り返し (BUG-0085) | `cirka` | `type/extern_field_unknown`・`resolve-v2/extern_field_unknown` |
    | 提案が正確な編集であること | すべて | `fixable/*` と `cirkalang_suggestions_fix_the_errors` (ほかの `fail` のケースも検査する) |

  - 項目 1 の案内を構文ごとの文言にした (C7): E1240 (`erased a : …` / `(0 a : …)`、`let erased t = …;` / `let 0 t = …`、
    `impl` の `{0 x : …}`)、関数の値の洗練の E0501 (`\d => if (d /= 0) { … } else { … }` / `if d /= 0 then … else …`)。
    `fail/type/type_at_runtime{,_v2}`・`type_bound_at_runtime` と `verify/fail/refined_values{,_v2,_dependent}`・`late_values`
    の期待出力を 1 回で更新した。
  - BUG-0083 は根本から直した (リテラルの既定の後に型をもう一度比べる)。項目 1 の別名の洗練の注が、既定で同じになった二つの型に
    誤って付いていたのも直した。リテラルのない同じ形 (入れ子のラムダの仮引数) は BUG-0088 に起票した。
  - 性能 (成功する経路、`cirka check`、デバッグビルド、5 回の最小。前 = 項目 2 の前のビルド、後 = 8c6fbb9):
    `tests/cirkalang/run/v010` (新しい `applied_lambda_literal` を除く 23 ファイル) 前 7.784 s・後 7.735 s、全ライブラリを
    読み込むプログラム 前 9.715 s・後 9.553 s。どちらも揺れ (回ごとに ±5%) の内で遅くなっていない。8c6fbb9 の前は推敲の
    適用ごとに引数の列を写していた (同じ計測で 7.914 s・9.855 s)。
  - 試験: `cargo test -p` (cirka-diagnostics・cirkalang-syntax・cirkalang-resolve・cirkalang-elab・cirkalang-check・cirka)、
    ホストの `--test workspace --test cirkalang --test driver --test bindgen`、`--test achc achc_json`。b176c81 で
    すべて通った (bindgen 8・cirkalang 29 (513 s)・driver 8・workspace 4・achc_json 1)。clippy (`--all-targets -D warnings`) と
    `cargo fmt --check` も通る。CirkaLang の検査器の単体試験 `v2_termination_help_names_the_header` は加えず、E0502 の v2 の
    案内は期待出力 `fail/total/non_terminating_v2` で確かめる (検査器の単体試験は v2 のモジュールを読まない)。
- 項目 2 のレビューの修正 (1ebb043 の後。8cf4759〜25c2ce2):
  - E1011 の legacy での読み直しは括弧の深さだけで制限していたので、括弧のない深い入れ子 (`\x =>` の連鎖・`if` の連鎖・
    `let … in` など) の v2 のファイルでスタックを使い切った (深さ 30 万の `if` で異常終了)。読み直しは `parser::Budget` (深さ
    `parser_v2::MAX_DEPTH`、字句 1 つに 16 歩) の内で行い、超えるものは読めないとみなす (aebc3d1、ADR-163)。ライブラリと試験の
    legacy のファイル 330 個は字句 1 つに 1.5 歩以下・深さ 11 以下。入れ子の束縛子 `(x : (y : …))` で legacy のパーサの時間が
    指数的に増える (n = 20 で 3.1 s) ことは BUG-0089 に起票した (8cf4759)。
  - 複数の名前の束縛子の書き換えが多重度 (`erased`・`lin`) を落としていた (450d946)。
  - 正確でなかった提案 (b5144c4・343e932): `Vec<Maybe Int>` は `Vec (Maybe Int)`、`Either String List<Int>` は
    `Either String (List Int)`、`!isZero x` は `not (isZero x)` (回復も同じ読み方)。多重度の置けない所の `ω` は提案を外し、
    `&` の案内と削除は被演算子の前の `&` (`length &xs`) だけにした (`x & 1` は消しても直らない)。3 回使った `i32` は使うたびに
    編集を付ける。
  - `ensures` の結果 (343e932): 適用された未定義の名前 (`all (…) xs`・`isSorted result` の `isSorted`) を結果としない。結果と
    読んだ名前は述語全体で覚え、ほかの使用はラベルにする (以前はラムダの中で最初に使うと、後の使用が食い違う 2 つ目の E1101 に
    なった)。
  - E1011 の案内は構文を選ぶ者 (`cirkalang_syntax::Chooser`) に合わせる (f77e937): 依存するパッケージのモジュールには
    `--syntax=` でなくそのパッケージの `cirka.toml` を示し、ライブラリには案内を付けない (`packages/wrong_syntax`)。
  - `/*`・`*/` の予約を検査する (E1001。`syntax-v2/reserved_markers`)。エラーのあるモジュールで `{-x}` を後の文字列の中の
    `-}` と組にしない (7673bc8、ADR-164)。
  - 試験の追加: 表示が同じ二つの型の注 (a1ec46e)、組の成分が型・事前条件のある関数の `f(a, b)` (5fa04bb。案内の `(Type)` の
    括弧も外した)、`cirkalang_suggestions_fix_the_errors` (00e6e83。`fail/fixable` の 5 つのプログラムは編集を段ごとに
    すべて行うとコンパイルが通り、ほかの `fail` のケースは編集を行った診断が同じ所で再び出ない。レビューで直した不正確な提案の
    どれを戻しても失敗することを確かめた)。
  - 記述の修正 (25c2ce2): ADR-159 (E1240 の案内は ADR-162 で宣言の構文の書き方にした)、設計判断 24 (a)・(c)・(e)、JSON の
    `ice` のレコード (`summary` が続かないのはパニックのフックのものだけ)、BUG-0088 の出力 (`4:39`・`_ True`)、上の表。
  - 直さなかったもの: legacy の `impl` の案内 `{0 x : …}` (`traits.rs`) は legacy では通らない経路なのでそのまま。
  - 性能 (成功する経路、`cirka check`、デバッグビルド、交互に 5 回の最小。前 = 1ebb043、後 = 25c2ce2): `tests/cirkalang/run/v010`
    (`applied_lambda_literal` を除く) 前 7.775 s・後 7.782 s、全ライブラリを読み込むプログラム 前 9.616 s・後 9.519 s。揺れの内で
    遅くなっていない (`/*`・`*/` の検査は字句の列を 1 回なめるだけ、`Budget` は読み直しの中だけ)。
  - 試験: `cargo test -p` (cirkalang-syntax 63・cirkalang-resolve 27・cirkalang-elab 71・cirka 11・cirka-diagnostics 20)、
    ホストの `--test workspace --test cirkalang --test driver --test bindgen` (workspace 4・cirkalang 30 (557 s)・driver 8・
    bindgen 8) がすべて通った。clippy (`--all-targets -D warnings`) と `cargo fmt --check` も通る。
- 項目 2 の Docker での受け入れ: レビューの修正の後の 11f3a05 で `scripts/ci.sh` が通った (`test result` の合計で 862 件が
  成功、失敗 0、無視 4。リークの報告なし。所要 1 時間 36 分)。
- 項目 3 (`crates/cirkalang-fmt` と `cirka fmt`) の実装 (ADR-165〜168、12-cirkalang.md §9.1 の設計判断 30〜33。未決事項 20・21 を
  確定にし、35〜39 を加えた):
  - コミット: 4084d90 (コメントと関数の頭の仮引数を記録する表層の表)・7a0c7a5 (v2 の正規の整形)・5dd27b6 (v2 の
    `fn borrow`)・9db1e9c (`cirka fmt`)・49bf152 (契約の前のコメント)・41abaa9 (整形のスナップショットと v2 のソース全体)・
    99d677d (legacy が自動で束縛した名前の記録)・d22025b (`--to-v2` の変換)・1f9af72 (E1011 の `--to-v2` の案内)・ba44aa5
    (`cirka fmt --to-v2`)・4a5a328 (`cirka::compile_with_library_dirs`・`cirka::fmt::to_v2_module`)・8995f07 (変換の検証の試験)。
  - 決めたこと: 設計の未決の問い 1〜8・10 は案 A (1: v2 は `borrow`・`borrowIO` を `fn` の名前と import の並びで受け付ける
    (ADR-168)、2: 種は推敲から `Type`・`LType`、ほかは `_`、3: legacy の `requires` は最後の仮引数の `refined(…)`、4: FILES が
    なければ標準入力から標準出力、5: ファイルの頭の印は読まない (`--syntax=` → `cirka.toml` → 既定)、6: `do` の最後の文の後に
    `;` を書かない、7: 波括弧の並びはソースどおり 1 行か複数行・幅 100・字下げ 2、8: ラベル・本体のない関数の仮引数の数は表層の
    表、フィールドの形の構築子は `ConDecl.from_fields`、10: 変換の後は案内だけを出す)。診断コード (問い 9): E1011 はもう一方の
    構文のファイル (項目 2 の `wrong_syntax`。`cirka fmt` では案内「format it with `cirka fmt --syntax=v2`」を加える)、E1012 は
    `--to-v2` が書けない形、E1013 は `--to-v2` なしの `cirka fmt` に渡した legacy のファイル。予約したバグの番号
    (BUG-0110〜0129) は使わなかった (新しいバグは見つからなかった)。
  - 試験:
    - 単体: cirkalang-fmt 40 (`to_v2` の `converts_clauses_to_a_match`・`names_parameters_without_capturing`・
      `writes_the_type_variables_in_brackets`・`keeps_preconditions_on_their_parameters`・
      `writes_expressions_in_their_one_form`・`writes_comments_as_lines_and_tabs_as_escapes`・
      `reports_what_the_v2_syntax_cannot_write` を含む)、cirka の `compile_with_library_dirs_counts_them_as_libraries`、
      `crates/cirka/tests/fmt_cli.rs` 10 (`fmt_to_v2_is_two_phase`・`fmt_to_v2_check_is_a_dry_run` を含む)。
    - 結合 (`tests/cirkalang.rs`): `cirkalang_fmt_snapshots`・`cirkalang_fmt_v2_sources`・`cirkalang_fmt_to_v2_snapshots`
      (`fmt-to-v2/` の 3 つと `fail/` の 5 つ。E1012 の形のうち 2 つは試していなかった: 下のレビューの修正)・
      `cirkalang_fmt_to_v2_same_ast_pairs` (`same-ast-as` の
      5 組)・`cirkalang_fmt_to_v2_conversions` (ライブラリのモジュール 4・実行テスト 14)・
      `cirkalang_fmt_to_v2_keeps_preconditions_of_function_values` (BUG-0074 のプログラムを変換し、`--contracts=check` で同じ
      出力と違反)・`cirkalang_fmt_to_v2_legacy_corpus` (ライブラリ 28 と tests/ の 189 のソース。レビューの修正で `fail/`・
      `parse/` を加え、`Vulkan/Sys` を外して 342)。
    - 交差: `tests/bindgen.rs` の `bindgen_v2_output_is_formatted`。項目 5 の v2 の `test` の題材 (`test/v2/`) は
      `cirkalang_fmt_v2_sources` で整形済みであることを確かめる。
  - 設計からの逸脱:
    - 変換の検証 (設計の §3 の 6): 変換したプログラムは、コマンド `cirka check --syntax=v2` と `cirka run --syntax=v2` (標準
      出力と終了コードを比べる) で、コンパイラの legacy のライブラリに対して検査・実行する。変換したライブラリのモジュールは
      コマンドではライブラリとして読ませられない (ライブラリの根は legacy で読み、`prim`・`trusted` はライブラリの外では E1009。
      プロセス内で環境変数を変えない) ので、各プログラムをプロセス内の `cirka::compile_with_library_dirs` (加えたディレクトリを
      プログラムの構文で、ライブラリより先に、ライブラリのモジュールとして読む) でビルドし、テストを検査し、MIR インタプリタで
      (-O0、リークなし) 実行する。設計の (d) (LLVM IR がバイト単位で同じ) は行わない。C の補助を持つ `run/v006/extern_records`
      は検査だけ (補助は `cirkalang_run` がリンクする)。インタプリタで実行しないのは C の補助を持つものと
      `-- skip-backend: interp` のものだけで、`run/v005/send` (スレッドを始めず `MVar` に値を入れるだけ) も実行する (初めの
      メモの「send はインタプリタで実行しない」は誤り。レビューの修正で試験の説明も直した)。
    - コーパス (設計の §3 の 7): ファイルの構文は頭の `-- syntax:`・名前・最も近い `cirka.toml` で分ける (`in_v2`)。
      `lib/cirkalang/vulkan/Vulkan/Sys.cirka` (2 万行) は変換の対象にしない (レビューの修正。初めはデバッグビルドでスキップして
      いたが、リリースビルドで試験を走らせるところがなかった。bindgen の出力で、v2 は `cirka bindgen --syntax=v2` で作り直す。
      時間は下の計測)。BUG-0088・BUG-0089 に当たるファイルはなく、除外していない。変換しないものは試験の表
      `TO_V2_CORPUS_UNCONVERTED` に書いた: `modules/shapes` の 2 つ (Prelude なしでだけ正しい。E1102。未決事項 39)、
      `run/v002/tests_stripped` (テストが名前解決できない。E1101。未決事項 38)、レビューの修正で加えた
      `fail/type/type_bound_at_runtime` (`erased`) と `parse/effect` (`effect`) (v2 の予約語の名前。E1012。Phase 1-4 で名前を
      変える)。失敗の試験 (`fail/`・`parse/` と、モジュールとパッケージの `<case>.stderr` のあるもの) は、それぞれのエラー
      (E1012 でも内部エラーでもない) になればよい。`CIRKA_FMT_ALL=1` (全プログラムの検査) は作っていない (Phase 1-4 の
      書き換えのときに)。
    - `--to-v2` は 2 段 (すべて変換してから書く)。初めは変換できないファイルがあっても変換できたファイルを書いていたが、
      レビューの修正で、1 つでも変換できなければ何も書かない (終了コード 1。`--check` は何も書かない)。
  - コメント: legacy のブロックコメントは `--` の行に、コメントの中のタブは空白に、リテラルの中のタブは `\t` にする。節を
    `match` にしたとき、最後の節の行末のコメントは初め位置のない `}` の後に出ていたが、レビューの修正で最後の腕の後に出る
    (`fmt-to-v2/clauses.v2` の `len`。未決事項 37 は確定)。
  - コーパス (開発中の計測、ホスト): tests/ の legacy のソースのうち名前解決できるものは、v2 の予約語を名前に使う
    `fail/type/type_bound_at_runtime.cirka` (`erased`) と `parse/effect.cirka` (`effect`) (E1012) のほかすべて変換でき、v2 で
    名前解決できた。変換の結果はすべて整形済み (`cirka fmt` で変わらない)。
  - 計測 (ホスト、リリースビルド (`cargo build --release -p cirka`)、各 3 回。CPU は Intel Core i5-3320M で 4 つとも最低の
    1.2 GHz、ほかの VM が CPU 時間の 8〜9 割 (`vmstat` の guest) を使い、load average 6〜8 の条件):
    - `cirka fmt --to-v2 --stdout lib/cirkalang/vulkan/Vulkan/Sys.cirka` (20,392 行 → v2 の 29,560 行): 10.18・9.84・9.52 s
      (最大常駐 479 MB)。`--no-sorts` でも 9.21・9.59・9.50 s で、出力は同じ (Sys には自動で束縛した変数がなく、推敲しない)。
      目標の 3 s を超えた (ゲートではない)。時間の大半は名前解決で、同じ条件の `cirka check --time-passes` (Sys を import する
      だけのプログラム) の「parse and resolve」が 4.56 s。`--to-v2` は legacy の解析と v2 での名前解決の確認で 2 回名前解決する。
      項目 4 の計測 (上) のとおり、この CPU の条件では名前解決が FEAT-0255 の基準の 3〜5 倍かかっている。
    - `cirka fmt --syntax=v2 --stdout` (変換した 29,560 行): 1.26・1.25・1.31 s (85 MB)、`--check` 1.26 s ×3 (終了コード 0。
      変換の出力は整形済み)。目標の 1 s をわずかに超えた (同じ条件)。
    - 小さいファイル: `--to-v2 --check` は `run/v004/proofs.cirka` (78 行) 0.25〜0.27 s、`Prelude.cirka` (798 行) 0.27〜0.28 s。
    - 試験 (ホスト、`cargo test -p cirka-integration --test cirkalang cirkalang_fmt_to_v2`): 5 つで 96 s (conversions が最長)。
      コーパスの試験だけでは 40 s。
- 項目 3 のレビューの修正 (指摘 15 件をすべて再現または確認し、すべて直した):
  - コミット: 04165b9 (行末のコメントをその行に残し、1 行に 1 つ)・9bea23f (最後の引数・項の hug を幅とほかの項だけで決める)・
    12fb354 (コーパスに `fail/`・`parse/` を加え、`Vulkan/Sys` を対象から外す)・ec748f4 (legacy の尺度を節のスコープで読む)・
    a7cb31c (束縛の組を分けるとき、組の名前が型の名前を捕まえない)・6fe98a2 (v2 が予約する演算子を E1012 に)・414c102 (`--to-v2` はすべて
    変換できたときだけ書き、変換済みの import は v2 で読む。`module_roots` の rustdoc)・17d0849 (試していなかった E1012 の
    形)・e251e76 (整形の確認で構築子の書き方を比べる)・4194c04 (`if` の連なりの規則を設計に)・773c46a (変換の試験の説明)。
  - コメント (指摘 1・7): 1 行に 2 つのコメントが来ると 1 つにまとめて内部エラー (`-- a -- b`) になり、行末のコメントが次の
    項目に付いていた。1 行に 1 つ (2 つ目は次の行) にし、並びの項目とブロックの最後の項目の行末のコメントはその項目の後に
    置く (設計判断 30、未決事項 37 を確定)。試験 `cirkalang_fmt_keeps_a_comment_at_the_end_of_every_line` (tests/ の v2 の
    ソース 118 のすべての行の末にコメントを加えて整形し、コメントを失わず冪等。修正前は 28 が失敗)。
  - 冪等性 (指摘 2): 最後の引数・演算子の最後の項を前の行から続けるかが、ソースの改行で変わっていた。ほかの項が最後の項の
    始まりとともに 1 行に収まるときだけ続ける (`Doc::Hug`。設計判断 30、ADR-165)。単体の
    `a_last_argument_hugs_only_when_the_others_fit`・`a_last_operand_hugs_only_when_the_others_fit`。
  - 変換 (指摘 3・4・5): legacy の尺度の変数を仮引数の名前に付け替える (`fmt-to-v2/clauses` の `down`)。構築子のパターンが
    束縛する変数を使う尺度と、付け替える名前を自分で束縛する尺度は E1012。`(num, other : num)` は、組の名前 `num` が型の `num` (大域) を
    捕まえないように付け替える (`fmt-to-v2/sugar` の `sumNum`)。`===`・`/*`・`*/` を含む演算子の名前は内部エラーでなく E1012
    (`fail/keywords`、単体の `reports_the_operators_that_the_v2_syntax_reserves`)。
  - `--to-v2` の CLI (指摘 6・8): 変換できないファイルが 1 つでもあれば何も書かず、注「no file was written: N of M files cannot
    be converted」で知らせる。import は、legacy で読むもののうち v2 としてだけ読めるもの (前の `--to-v2` で変換したもの) を
    v2 で読む: 直した後に同じコマンドで続けられ、パッケージを 1 ファイルずつ変換できる (以前は変換済みの import が E1011)。
    試験 `fmt_to_v2_is_two_phase` (改めた)・`fmt_to_v2_reads_the_imports_converted_before` (ディレクトリとパッケージ)。
  - E1012 の形 (指摘 9): `fmt-to-v2/fail/more_args` (型の段の定義 `endo` を通して、シグネチャの仮引数より多い引数。legacy では
    実行できる)・`fail/too_deep` (300 段の入れ子)・`fail/clauses` の `hold` (仮引数の名前を束縛する尺度)、単体の
    `stops_where_the_stack_budget_ends` (スタックの予算で止まる)。試していない E1012 は「シグネチャのない定義」だけで、名前
    解決が先に E1107 にする (変換に届かない)。
  - `ConDecl.from_fields` (指摘 10): 整形の確認が使う `structure_compact` はこの印を比べる (両構文を比べる `structure` は外した
    まま)。`C Int Bool;` を `C : Int -> Bool -> T;` と書いても確認を通っていた。単体の `constructors_keep_their_form`、
    `fmt/declarations` に種のある `Cell` と、型のある構築子と混ぜた `Pair`。
  - `if` の連なり (指摘 11): 枝はすべて 1 行かすべて開く規則を設計判断 30・ADR-165 に書き、`fmt/expressions` の `sumFrom` を
    例にした (規則は変えない: `} else {` の形がそろう)。
  - 文書の誤り (指摘 12〜15): 上のメモ・設計判断 32・10-testing.md・試験の説明を直した。`Vulkan/Sys` はスキップせず対象から
    外した (受け入れの「スキップなし」を満たす)。`to_v2_module` の rustdoc の頭の `module_roots` の説明を移した。
  - レビューでの確認 (参考): tests/cirkalang/run の legacy のプログラム 113 はすべて変換・検査・実行でき、両構文でビルドできる
    107 は LLVM IR がバイト単位で同じだった。
  - 試験 (ホスト): `cargo test -p` cirkalang-fmt 49・cirka 26 (`fmt_cli` 11)・cirkalang-syntax 66、`--test workspace --test
    cirkalang --test driver --test bindgen` (workspace 4・cirkalang 38 (869 s)・driver 8・bindgen 9。整形の試験の
    `cirkalang-fmt-to-v2-corpus` 342・`cirkalang-fmt-v2-comments` 118・`cirkalang-fmt-to-v2` 10 はスキップなし。ホストの
    スキップは環境による 5 つ (vulkan の見出し 2・libopenblas 2・glslc 1) だけ) がすべて通った。clippy (`--all-targets -D
    warnings`)・`cargo fmt --check`・`cargo build -p cirka -p achc` も通る。
  - 気づいたこと (この修正の範囲外として残す): 数千段の入れ子の legacy の宣言は、E1012 を出すまでに時間とメモリがかかる。段ごとに字下げが
    2 増えるので印字した v2 のテキストが段数の 2 乗の大きさになり (4,000 段で 16 MB)、それを確認 (`check::same_module`) と
    `too_deep` で 2 回構文解析する (デバッグビルドで合わせて約 4 s・297 MB。2 万段は 2 分を超えた)。構文解析・名前解決・変換・
    印字はどれも 4,000 段で 0.2 s 未満。v2 で書けない深さを印字の前に知れば避けられる。同じプログラムは `cirka check` でも
    4,000 段で 21 s かかる (推敲と Core への変換。BUG-0069)。BUG-0110 に起票した。
- 項目 3 の Docker での受け入れ: レビューの修正の後の 8f3b744 で、受け入れ条件の 1〜4 (`cargo fmt --check`・`clippy --workspace
  --all-targets -D warnings`・対象クレートの単体テスト (`cirkalang-fmt` を含む)・`scripts/build-runtime.sh` と `--test workspace
  --test cirkalang --test bindgen --test driver`) が通った (bindgen 9・cirkalang 38・driver 8・workspace 4 件。ハーネスの
  スキップ 0 件、Z3 は Docker の 4.8.12)。
- D12 (392994a) が -O2 に与えた影響の調査。項目 1 の前の c0e4928 と HEAD (db7d05b) の `cirka` を比べた (ホストのリリースビルド)。
  上のコーパスの確認で -O2 の MIR・LLVM IR が変わった 4 件が対象。
  - 結論: 回帰はなく、コードは変えない。4 件の差は最適化器が変わったからではなく、最適化器に入る Core が変わったから。
    Phase 1-3 は `cirka-core`・`cirka-mir` を変えていない。
  - 確かめ方:
    - c0e4928 の最適化前の Core で、`primRefine` の適用をその値に置き換えた。結果は、4 件とも HEAD の最適化前の Core と
      局所の束縛子の名前を除いて同一になった。対照の比較 (置き換えないもの、HEAD の引数を 2 つ入れ替えたもの) は、
      違いを検出した。
    - 置き換えた Core をどちらの版の最適化器にかけても、LLVM IR は HEAD の -O2 とバイト単位で同じだった。
  - 仕組み:
    - c0e4928 では、`primRefine` (Core の大きさ 3) が最初の簡約でインライン展開され、`let! x = arg in x` が残る。
    - `arg` が構成子の適用・静的な値・未評価の変数だと、これを簡約する規則がない (BUG-0112)。
    - 残った本体の変数が、4 つの構文的な判定を妨げていた: `is_constant`、`single_con_tail` / `known_tails`
      (case-of-case)、`strict::type_of` (FEAT-0066)、`join::returns` (積の合流)。
    - D12 の後はこの形ができない。そのため、印のない同じプログラムと同じ最適化になる。
  - 4 件の差:
    - `forward_refs`: 事後条件のある定数 `seven` が `Inline::Always` になり、CAF でなくなった。
    - `string_search_paths`:
      - `Data.String.slice` のインライン展開の後で case-of-case が働き、`slice` ごとの `I#` の箱がなくなった
        (`rangesB$w$c` の確保の場所 2 → 0)。
      - 代わりに `s` が `@owned` になり、`dup` が増えた (9 → 19)。
      - 積の合流の `UTup3` を通る欄が評価済みと分からなくなり、`cirka$bytes_find_loop` に `$u`・`$slow`・`$slow$u` ができた
        (検索ごとにタグの判定 1 つ。BUG-0113)。
      - LLVM の関数は 87 のうち 80 が同一。
    - `string_views`: 違うのは、1 回だけ走る `Main.day$c$w`・`$static$init`・`main$init$lam1` だけ。繰り返す部分
      (sumBytes・palindrome・words・showChars) は同一 (LLVM の関数は 48 のうち 45 が同一)。
    - `string_bytes`: `Data.String.slice$w$c` の分岐の形だけ。MIR の alloc / dup / drop / force の数 (43 / 8 / 87 / 20) は同じ。
  - 実行時の確保の回数 (`CIRKA_STATS=1`):
    - `string_search_paths`: 3,974,964 → 2,993,737 (−24.7%)。ほかの 3 件は同じ。
    - `slice` を繰り返す計測用のプログラム: search_ranges 36,040,007 → 7、bytes_ops 22,440,007 → 2,640,007。
  - 実行時間:
    - 測り方: ホストで -O2 の実行ファイルを前後交互に走らせ、95% の信頼区間はブートストラップで出した。CPU は 1.2 GHz の
      ままで、別の VM が CPU 1.2〜1.4 個分を使っていた。
    - HEAD / c0e4928 の中央値の比:
      - `string_views` 1.012・0.996 (200 回)
      - `string_bytes` 0.992
      - `string_search_paths` CPU 時間 0.932 [0.922, 0.948]
      - `forward_refs` 1.000・0.997
    - 負荷の高い 2 回目では、経過時間が `string_views` 1.069・`string_bytes` 1.078 になった。どちらも信頼区間が 1 を含み、
      CPU 時間 (1.013・1.010) も 1 を含む。2 件は実行するコードがほぼ同じ (1 回だけ走る関数か、分岐の形だけが違う) なので、
      揺れと配置によるもの。
    - 計測用のプログラムの CPU 時間の比: search_ranges 0.597、bytes_ops 0.787。
  - 範囲外として起票:
    - BUG-0111: Prelude の `show` が 2 乗の時間を使う。このため、調査で `string_views` の入力を大きくできなかった。
    - BUG-0112: `let x = e in x` を簡約しない場合がある (上の仕組み。利用者のコードの `wrap x = x; seven = wrap 7` も
      CAF のまま残る)。
    - BUG-0113: `whnf_params` が `UTup` の欄を評価済みと見なさない (上の `string_search_paths` の `$slow`)。
- 最後のゲート (db7d05b、2026-12-14): 正しさの検査はすべて通った (4 つのプログラムの検査、`--dump=rn` が同じバイト列
  (none 9,525,365・use 9,526,480 バイト)、`--extern-items=all` (legacy 37.0 s・v2 36.9 s)、生成 legacy 3.692 s・v2 1.008 s)。
  時間の 3 回の中央値は none で legacy 6.370 s・v2 6.017 s (比 0.945)、use で legacy 9.029 s・v2 10.089 s (比 1.117)。同じ回の
  基準の版は none で FEAT-0255 の版 5.762 s・main (571d7e5) 5.735 s、use で 9.796 s・9.861 s。GATE FAIL は、none の legacy が
  main の 1.111 倍、use の v2 が legacy の 1.117 倍で、どちらも上限 1.10 を超えたことによる。幅は 23〜32% で、ほかの VM の
  負荷による揺れが大きい。
- 揺れのない比較として、Docker の callgrind で `cirka check` の命令数を数えた。負荷に依らず、同じバイナリでほぼ同じ仕事を
  する legacy と v2 の差は 0.02% 以下だった。段ごとの比較は、関数の自己の命令数をクレートごとに足して行う。malloc が空きを
  まとめる時期が段の間で動き、包含の命令数では 1 億を超える量が段の間で入れ替わることがあるため。

  | 版 | none 全体 | none 推敲器 (`cirkalang_elab`) | use 全体 | use 推敲器 |
  |----|-----------|-------------------------------|----------|------------|
  | main (571d7e5) | 6,723.2 M | 1,104.9 M | 10,393.7 M | 2,198.2 M |
  | Phase 1-2 (19836bd) | 6,674.2 M | 1,136.4 M | — | — |
  | db7d05b | 6,792.9 M | 1,202.7 M | 10,543.6 M | 2,362.7 M |
  | 5127372 (下の修正の後) | 6,694.0 M | 1,138.5 M | 10,354.4 M | 2,212.9 M |

  - db7d05b は main より全体で none +1.0%・use +1.4% 多かった。構文解析 (`cirkalang_syntax`) は 1.29 億減ったが、推敲器が
    none で +8.9% (Phase 1-2 で +2.9%、Phase 1-3 で +5.8%)、use で +7.5% 増えていた。
  - v2 / legacy (同じバイナリ): db7d05b で none 0.9998・use 1.0002、5127372 で none 1.0000・use 1.0001。v2 の出力の検査は
    legacy と同じ量の仕事をする。ゲートの経過時間の比 (none 0.945・use 1.117) の差は揺れによる。
- 推敲器の増えた分の内訳 (関数ごとの自己の命令数と呼び出しの辺):
  - Phase 1-2 (none で約 3,150 万): 依存の順の推敲 (`order.rs`)。シグネチャと本体の大域の使用を集める AST の走査、グラフ、
    強連結成分、結果を項目の順に戻す並べ替え。機能そのものの費用で、Phase 1-2 のレビューで合格済み。変えない。
  - Phase 1-3 (none で約 6,630 万): 型の頭だけを見る判定が、毎回型の値を深く複製していた (値の複製は、引数の列と閉包の
    環境まで複製する)。
    - 厳密な洗練の比較 (`unify_part`・`sub_part`・`refinement`)
    - `has_refined_parts` (照合のたびに両方の型)
    - `zonk_coercion` (zonk する適用ごとに、頭を見る前に引数の `Vec` を作っていた)
    - BUG-0076 の判定 (`may_be_type`・`is_sort`。実行時の引数ごとに型を 2 回)
    - ラムダの仮引数の型
- 修正 (5127372、`perf(cirkalang-elab)`):
  - `Ev::force_ref`・`Ev::whnf_ref`: 借用した値の `force`・`whnf`。頭が解けたメタのとき、または頭の定義・プリミティブが
    展開・簡約されるときだけ複製する (`Cow`)。`Metas::is_solved` は、解を複製せずに解けたかを見る。
  - これを `refinement`・`sub_part`・`unify_part`・`precondition`・`unify_preconditions`・`has_refined_parts`・
    `may_be_type`・`is_sort` に使う。`Ev::unify`・`Ev::sub` の入口で両辺を複製していたもの (main からある) もなくした。
  - `zonk_coercion` は、頭が `primCoerce` で引数が 4 つ以上と分かってから引数を集める。`is_universe_valued` は本体が
    `is_sort` と同じなので、それを呼ぶ。ラムダの仮引数の型は複製せずに参照する。
  - 計算するものは変えない。`whnf_ref` は `whnf` と同じ値を返し、同じだけ燃料を使う (単体テスト
    `heads_are_read_without_copies`)。`precondition` は、2 引数の大域の基の型を簡約する前に `subsetOf` かを見るようにした
    (結果は同じで、簡約が減る)。
- 修正の後: 推敲器は none で 1,138.5 M (db7d05b から −5.3%、Phase 1-2 から +0.2%)、use で 2,212.9 M (db7d05b から −6.3%、
  main から +0.7%)。全体は none で main より 0.44%、use で 0.38% 少ない。none の推敲器に残る main との差 (+3.0%) は、
  Phase 1-2 の依存の順の推敲による。
- 最後の Docker の受け入れ (c93e8d4、2026-12-19〜20。受け入れ・ゲート・`scripts/ci.sh` を順に 1 つずつ):
  - 受け入れ: `cargo fmt --check`・`clippy --workspace --all-targets -D warnings`・対象クレートの単体テスト (`cirkalang-fmt` を
    含む。`cirkalang-elab` は `heads_are_read_without_copies` を含む 72 件)・`scripts/build-runtime.sh`・`--test workspace
    --test cirkalang --test bindgen --test driver` が通った (bindgen 9・cirkalang 38・driver 8・workspace 4 件。どれも失敗・
    無視 0)。ハーネスのケースはどれも `0 skipped` (`cirkalang-fmt-to-v2-corpus` 342・`cirkalang-run` 132・
    `cirkalang-type-fail` 133・`cirkalang-fmt-v2-sources` 118・`driver-core` 36 件など)。Z3 が要る `int_recursion_needs_z3`・
    `cirkalang_verify_libraries` も走って通った。
  - ゲート: GATE PASS。正しさの検査はすべて通った: 両構文の生成 (legacy 20,392 行・v2 21,649 行。legacy の出力は
    `lib/cirkalang/vulkan/Vulkan/Sys.cirka` とも、FEAT-0255 の版と main の出力とも 1 行目のほかは同じ)、v2 の出力に
    ブロックコメント・タブなし、4 つのプログラムの検査、`--dump=rn` が同じバイト列 (none 9,525,365・use 9,526,480 バイト)、
    `--extern-items=all` (legacy 26.6 s・v2 27.6 s)。最大 RSS はどれも 435〜436 MB。今回はほかの VM の負荷がなく (計測の間の
    guest 0%。CPU は 4 つとも 1.2 GHz のまま)、3 回の幅は 0.2〜6.8%。3 回の中央値:

    | プログラム | legacy | v2 | v2 / legacy | FEAT-0255 の版 | main (571d7e5) | legacy / main | v2 / main |
    |------------|--------|----|-------------|----------------|----------------|---------------|-----------|
    | none | 4.977 s | 4.990 s | 1.003 | 4.816 s | 4.886 s | 1.019 | 1.021 |
    | use | 7.176 s | 6.901 s | 0.962 | 6.916 s | 6.768 s | 1.060 | 1.020 |

    比はどれも上限 1.10 の内。use の legacy / main の 1.060 は legacy の 3 回の幅 (6.8%) の内で、命令数 (上の callgrind の
    表) では use の全体が main より 0.38% 少ない。時間の上限 5.0 s には、同じ回に測った FEAT-0255 の版の中央値と、その版の
    基準の時間 (none 1.99 s・use 2.69 s) の比 (このマシンの係数。none 2.420・use 2.571) を掛けた (12.1 s・12.9 s)。CPU が
    1.2 GHz のままのこのマシンでは、どの版も 5.0 s を超えるため (上の fb24720 の記録)。
  - `scripts/ci.sh`: 通った (`ci: all stages passed`)。ThreadSanitizer・Vulkan のヘッダ・Vulkan の装置と検証層と glslc・
    OpenBLAS と LAPACKE のどの構成も走り、飛ばした段はない。`test result` の 59 行の合計で 942 件が通り、失敗 0、無視 4
    (`achc_compat`・`compat_child`・2 回の `alloc::tests::thp_child`。どれも以前からの意図したもの)。リークの報告はない。
  - legacy のテストは、FEAT-0303 のメモに挙げた意図した変更のほかは変わらず通る。その一覧は Phase 1-4 で v0.1.0 の
    CHANGELOG に載せる。
