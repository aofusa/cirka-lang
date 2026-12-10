# FEAT-0305: v0.1.0 構文: 名前解決・推敲・契約・文法の確定 (Phase 1-2)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303, FEAT-0304
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, [13-verification.md](../../design/13-verification.md), ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の 2 段目。Phase 1-1 (FEAT-0304) の v2 のパーサの上で、v2 のプログラムの意味に関わる
部分を決めて実装する: 型変数の自動の暗黙束縛をやめる、同じモジュールの後ろの定義を型から参照できるようにする、`requires` を
関数全体の事前条件にする、多引数の `match` の停止性の判定と一時的な組の確保をなくす、§9.1 の未決事項を確定する。
Phase 1-1 のレビュー (Antigravity) の観察事項も扱う。

## 作業内容

- [x] v2 のモジュールでは、型の中の束縛されていない小文字の名前を暗黙引数にせず E1101 にし、`[implicit a : Type]` を案内する
      (`cirkalang-resolve`)。legacy は従来どおり自動で束縛する。v2 の既存のテスト・題材に `[implicit …]` を明示する
- [x] 型シグネチャ・洗練型・契約から、同じモジュールの後ろで定義した関数を参照できるようにする (E1121 の緩和、`cirkalang-elab`)。
      本当の循環はエラーにする
- [x] v2 の `requires (p)` を、すべての仮引数を参照できる関数全体の事前条件にする (仮引数の順序・最後の仮引数を含まない条件・
      仮引数のない関数)。`--contracts=verify` と `--contracts=check` の両方で働き、`off` と証明済みでは実行時のコストがない
- [x] 多引数の `match` (`match (xs, ys) { … }`) の関数が `total` の停止性の判定を通り、最適化後に一時的な組の確保が残らない
- [x] §9.1 の未決事項を確定する: `fn … do { … }`、`borrow x as a in r { … }` / `borrowIO`、`effect` の操作の名前付きの仮引数、
      宣言のブロックの最後の `;` の省略、`ensures` の書き方。導入しないもの (`f(x, y)` の呼び出し・単一の式の関数・複数の名前の
      束縛子・ブロックコメント) を仕様として書く
- [x] FEAT-0303 の本文を Phase 1-2 の変更 (名前解決・推敲・契約) に合わせる

## 受け入れ条件

- [x] `Nat` を `nat` と誤記した v2 のプログラムが暗黙引数にならず、E1101 と `implicit` の案内でエラーになる回帰テスト
- [x] 型シグネチャ・洗練型・契約から同じモジュールの後ろの関数を参照する v2 のプログラムが E1121 にならず通る回帰テストと、
      本当の循環のエラーのテスト
- [x] 複数の仮引数にまたがる `requires (lo <= hi)` が `--contracts=verify` (Z3) と `--contracts=check` の両方で期待どおりに働き、
      証明済み・`off` で実行時のコストがない (最適化後の MIR / LLVM IR が契約のない関数と同じ) ことを確かめるテスト
- [x] `vzip` (`match (xs, ys)`) を含む多引数の依存型の関数が `total` を通り、一時的な組の確保が残らないことを確かめるテスト
- [x] 新しく確定した構文 (`fn … do { … }`・`borrow x as a in r { … }`・名前付きの `effect` の操作の仮引数・宣言のブロックの最後の
      `;` の省略) の単体・スナップショット・実行のテスト
- [x] Docker の中で `cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・
      `cargo test -p cirkalang-syntax -p cirkalang-resolve -p cirkalang-elab -p cirkalang-check -p cirkalang-lower -p cirka`・
      `cargo test -p cirka-integration --test workspace --test cirkalang` が通る
- [x] `AGENTS.md` に変更がない
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- 指示とレビューの結果は `docs/artifacts/agy-handoff/phase1-2-instructions.md` (git 管理外)。
- 多引数の `match` (12-cirkalang.md §9.1 の設計判断 19・20、ADR-153): 原因はパーサではなく推敲器だった。`match (xs, ys)` は
  組 `MkPair xs ys` を `let scrut$` に束縛してその 1 列を照合していたので、変数が精密化されず、停止性の判定は組のフィールドしか
  見なかった (legacy の `case (xs, ys) of` も同じく E0502)。`elab_case` に、相異なる束縛された変数の組で選択肢がどれも同じ長さの
  組のパターンか `_` のとき、節と同じ多列の照合にする経路を加えた (`tuple_scrutinee`)。パーサ・名前解決・`cirkalang-check`・
  Core は変えていない。v2 の `vzip` の TT は legacy の節の版と同一になる。
  - 計測: 変更前は、`vzip` だけのプログラム (調査の `vzip_v2_nt` と、節で書いた `vzip_legacy_nt`) の -O0 の差が MIR 70 行・
    LLVM IR 2184 行 (`scrut$` の組の確保とその case)、-O1・-O2 では最適化 (既知の構築子への case) が組を消して同一だった。
    `match_tuple.cirka` は変更前はコンパイルできない (E1230・E1200・E0502)。変更後は `match_tuple.cirka` と節で書いた版
    (`match_tuple_clauses.cirka`) の MIR と LLVM IR が -O0 でも -O2 でも同一 (`cirkalang_tuple_matches_are_clauses`)。
  - 決めたこと: 組全体を名前で受ける選択肢 (`p => …`) があれば `match` 全体を組の経路にする。変数でない成分を含む組も組の経路の
    まま (-O1 以上では組が消える)。欠けた場合は組で示す (`(Red, Green)`。成分の外側の括弧を省き、演算子の構築子は `_ :: _`)。
    E0502・E1230 の案内の文言 (節の言い方) は Phase 1-3 で見直す。`match` (`case`) の E1230 の案内には、節の E1230 にある
    「`partial` と宣言する」案内がない。設計判断 20 で `partial` な関数の `match` も `panic` するので、v2 では (節がないので)
    その案内が要るが、案内の文言とあわせて Phase 1-3 で直す (legacy の `fail/type/do_pattern_missing.stderr` も変わる)。
  - `partial` な関数の `match` (`case`) の欠けた場合は節と同じく `panic` する (未決事項 3 とあわせて確定。設計判断 20)。
    ただし型と消去される値の中は E1230 のまま: `let 0` の値は実行時と同じ多重度で検査する (`self.erased` で区別する) ので、
    多重度だけを見ると `panic` を置いてしまい、その `panic` は E0507 の検査 (`erased_uses`) にも載らない (調査の案からの補正)。
  - 推論する `match` の結果のメタ変数から外す (マスク) のと、ゴールのメタ変数から外す (`prune_refined`) のは、選択肢が分解する
    (変数と `_` 以外のパターンを書く) 組の変数だけ。単一の変数の場合にその変数を外すのと同じ扱い。初めはすべての組の変数を外して
    いたので、`_` だけで受ける変数に依存する型 (`vsum (match (b, n) { (True, _) => v; _ => v; })` の暗黙引数、注釈のない
    `let`、`pure` の引数) が E1200・E1210 になり、組の経路で通った legacy のプログラムも壊れた (レビューの指摘で修正。
    `tuple_match_keeps_unsplit_variables`、`run/v010/match_tuple_infer.cirka`)。
  - 互換性 (v0.1.0 の CHANGELOG の互換性のない変更に載せる): 分解する組の変数は単一の変数への `match` と同じく精密化される
    ので、期待する型がまだ分からない `case (x, y) of` の型は分解する変数に依存できない (BUG-0022 と同じ制限)。組の経路では
    変数を精密化しなかったので、それで通った legacy のプログラム (`vsum (case (n, m) of (Z, _) => v; _ => v)`) が E1200 に
    なる。型の注釈で直る (`tuple_match_types_follow_single_matches`)。ほかは緩和 (E0502・E1230・E1200 が消え、ありえない
    選択肢は W1231)。
  - 見つけて直した既存の問題 (レビューの指摘): ほかの列の添字の単一化ですでに精密化した列を、値の分からない変数として分解して
    いた。`match (xs, n)` (`xs : Vect n a`) と、先頭の節が添字を変数で受ける節 (`vlen n VNil = 0; vlen (S k) (VCons _ xt) = …`。
    節では以前から) で、ありえない組み合わせ (`(VNil, S _)`) が欠けた場合 (E1230) になり、分解で作るフィールドが既知の値と
    無関係になって E1200 になった。添字の単一化で値を得た変数を `Cxt::refined` に覚え、`split_con` はその値の構築子と合わない
    構築子の選択肢を作らず、合う構築子のフィールドを値の引数に精密化する (フィールドは実行時の値を持つので case は残る)。
    `split_lit` は既知のリテラルと合う行だけを残し、照合を作らない。値が構築子の形でないときは従来どおり。spec-v0.0.1.md §4.5
    の依存パターンマッチの規則 (両方が構築子なら引数ごとに単一化し、構築子が異なれば到達不能) どおりなので、仕様は変えない。
    以前はありえない組み合わせの節も書く必要があったので、書いていた legacy のプログラムでは、その節が W1231 (到達しない節)
    になる (リポジトリのテスト・ライブラリ・ベンチには該当なし)。消去される変数の分解は、列の順序によらず E0304 のまま
    (`refined_columns_are_matched_knowing_their_value`、`run/v010/match_tuple_order.cirka`、`run/v010/match_tuple_case.cirka`
    の `vlen`・`vlenC`)。
  - 見つけて直した既存の問題: 照合する列が `Nat` のとき、ほかの列のリテラルのパターンまで `Nat` の構築子にしていた
    (`f : Nat -> Int -> Int; f 0 0 = 1` も `case (n, i) of (0, 0) => …` も E1200)。照合する列のパターンだけを変換する
    (`nat_literals_stay_in_their_column`)。
  - テストの `-- syntax:` の見出しを `cirkalang_type_errors` と `cirkalang_verify` でも読む (`compile_case`。`cirkalang_run` と共通)。
  - テスト: `run/v010/match_tuple.cirka` (v2: `vzip`・3 変数・依存する列・入れ子・`maxComm` の証明) と節の版、
    `run/v010/match_tuple_case.cirka` (legacy の `case (x, y) of`: `_` の選択肢・引数を入れ替える再帰・証明・`_` だけで受ける
    変数に依存する型・添字が後の列・ラムダ・`partial`)、`run/v010/match_tuple_infer.cirka` と `run/v010/match_tuple_order.cirka`
    (v2)、`fail/type/match_tuple_missing.cirka`、`verify/pass/measure_tuple.cirka` (Z3。ホストにはないので Docker で確かめる)、
    `cirkalang-elab` と `cirkalang-check` の単体テスト。
- 型変数の宣言 (12-cirkalang.md §9.1 の設計判断 21 と 5、ADR-154): v2 のモジュールでは型の中の束縛されていない小文字の名前を
  暗黙引数にせず E1101 にする。名前解決がモジュールの構文から受け取るのは 1 ビット (`Syntax::binds_free_names`) だけで、
  AST に構文の印はない。`Resolver::free` が legacy では名前を集め (`Free::Bind`。従来どおり)、v2 では報告する (`Free::Report`)。
  - 診断: 宣言 1 つにつき名前ごとに 1 回の E1101 (後の使用は副ラベル「also used here」)。大文字と小文字だけが違う 2 文字以上の型が
    修飾なしでただ 1 つ見えていれば ``did you mean `Nat`?``、続いて宣言の場所の案内 (関数・メソッド・extern の関数は
    角括弧を付けた頭 `fn f[implicit x : Type]` (仮引数の並びが続く)、構築子・`data` の型・`prim` は型の前の `[implicit x : Type] -> …`、`impl` は
    `impl[implicit x : Type] …`)。取り込んだモジュールの private な名前は E1106。同じ位置の E1101 は 1 回だけ (`effect` の操作の
    型とハンドラのフィールドの型)。
  - `impl` の変数: AST に `ImplVar` (名前・位置・多重度・種) を置き、v2 は `implicit` (多重度は legacy と同じく種による)・
    `erased`・`many` を受け付ける (`lin` は E1006)。v2 の `impl` は頭と制約を自動で束縛せず、宣言した変数は後の種・制約・頭で
    見える (推敲器の文脈と同じ)。`many` を種の変数に付けると推敲器で E1240。種が前の変数の `implicit` は 0 (レビューの修正。
    下記)。rast の `Impl::vars` は変数ごとに種と多重度を持つ (`rast::ImplVar`。以前の `kinds` を置き換えた)。
  - 生成するコード: `effect` の操作は仮引数ごとの `{0 p : _}` と行の `{0 es : _}`、`deriving` のインスタンスは `data` の仮引数
    (種は推論、多重度 0: AST の `ImplVar` の種が `None`) を宣言する。どちらも legacy の自動の束縛と同じ順序・位置・意味
    (見えている大域の名前と同じ名前の仮引数を除く: レビューの修正。下記)。
  - 調査の設計からの変更: extern のブロックから展開した型 (定数・フィールドの関数) は型変数を持てないので、宣言の案内を出さない
    (`Site::Extern`。設計では型の前の案内)。AST の印字は、種を推論する変数を `{a}`、多重度を `{0 n : K}`・`{w n : K}` と書く。
    v2 のパーサの `BItem::Binder` の `implicit_kw` は `mult.is_none()` と同じなので取り除いた。
  - 見つけた既存の振る舞い (変えていない): legacy の `impl` の宣言した変数は、同じ名前の大域の名前が見えていると頭ではその大域の
    名前になる (自動の束縛と同じく、名前が見つからないときだけ変数になる。`impl {id : Type} -> Show (Box id)` は E1121 と
    E1256)。v2 では宣言した変数が局所の名前として大域の名前を隠す (同じ v2 のプログラムは通る)。`deriving` が宣言する変数は
    レビューの修正で legacy でも隠すようにした (下記)。
    種を `_` と宣言した `impl` の変数は、種が型なら多重度 ω になり、Core Lint の内部エラーになっていた (両方の構文で以前から。
    BUG-0072 を起票。`erased a : _` は多重度を明示するので起きない)。レビューの修正の後は使う所の E1240 になる (下記)。
  - 計測: legacy の 10 のプログラム (効果 4 つ・`derive`・`zlib` (Foreign の `impl {n : Int} ->`・Data.Borrow の
    `impl {a : LType} ->` と自動で束縛する `r`)・`trait_num`・`raii_release`・`io_after_case`・`result_try`) の rn と TT の
    ダンプが、変更前と、シグネチャの変更の後・`impl` の変更の後でバイト単位で同一。v2 の `match_tuple*` は構築子の変数を自動の束縛と同じ順に宣言した
    ので、TT が legacy の節の版と同一のまま。
  - テスト: `cirkalang-resolve` (`v2_reports_undeclared_type_variables`・`v2_shows_where_to_declare_a_type_variable`・
    `v2_suggests_a_type_that_differs_in_case`・`v2_declared_type_variables_resolve`・
    `v2_programs_keep_the_implicit_arguments_of_legacy_modules`・`v2_private_names_in_types_are_private`・
    `effect_operations_declare_their_variables`・`v2_impls_declare_their_variables`・`v2_impls_report_undeclared_variables`・
    `legacy_impls_bind_the_names_of_their_heads`)、`cirkalang-syntax` (`effect_operations_declare_their_variables`・
    `impl_variables_have_multiplicities`)、`cirkalang-elab` (`impl_variables_take_their_declared_multiplicities`・
    `impl_variables_of_types_are_erased`: `erased`・`many`・E1240・`implicit n : Nat` の E0304)、`cirka`
    (`reports_undeclared_type_variables_in_the_v2_syntax`・`compiles_generated_code_in_the_v2_syntax`)、
    `fail/resolve-v2/lowercase_type.cirka` (受け入れ条件の `nat`) と `undeclared_vars.cirka`、`run/v010/type_vars_v2.cirka`、
    `parse-v2/traits.cirka`。v2 の既存の題材 (`syntax_v2`・`match_tuple*`・`mixed_syntax` の `NewLib/Shapes`・`parse-v2` の
    `functions`・`data`・`implicit_types`) は型変数を宣言するように直した。
  - 未決事項として §9.1 に残したもの (18–20): スコープを持つ型変数、`[implicit a]` の略記と `impl` の `implicit` の既定、
    `cirka fmt --to-v2` が自動の束縛を宣言に書き換える形。
  - 互換性 (v0.1.0 の CHANGELOG に載せる): v2 のプログラムで型変数を宣言せずに書いていたもの (Phase 1-1 では通った) は E1101
    になる。`impl` の角括弧に `erased`・`many` を書ける。`lin` の E1006 の文言が変わった。legacy では、`deriving`・`effect` の
    仮引数が見えている大域の名前と同じでも通るようになった (以前は型エラー)。`impl {a : _}` で `a` が型のもの (BUG-0072) は
    内部エラーから使う所の E1240 になった。
  - レビューの指摘で直したこと (12-cirkalang.md §9.1 の設計判断 3・5・21、未決事項 7・19 も直した):
    - 種が前の変数の `implicit` (`impl[implicit k : Type, implicit a : k]`。v2 では種から前の変数が見える) は、種 `k` が
      `Type` などの種でないので `a` が ω になり、`k` が `Type` の所で使うと型 `Int` を実行時に渡して Core Lint の内部エラーに
      なった (legacy では書けない)。種が前の変数か、それで止まった計算 (矢印の先も見る) なら、関数の暗黙引数と同じく 0 にする
      (`may_become_sort`。`List k` は値の型なので ω のまま。メソッドが実行時に使うなら `many`)。`run/v010/impl_kind_vars.cirka`・
      `impl_variables_of_variable_sorts_are_erased`。
    - インスタンスを使う所で、多重度が 0 でない変数に型を渡すことになれば E1240 にする (`runtime_type_arg`。E0304 の検査と
      同じ所で、その前。E0304 の「ω で束縛する」案内は型には誤りなので)。`impl[implicit k : Type, many a : k]` は `P Nat Z` で
      使えるが、`P Type Int` で使うと内部エラーだった。案内は `erased` にすること、種を `_` と書いた変数 (BUG-0072) なら種を
      書くこと。`fail/type/impl_type_at_runtime.cirka`・`instances_do_not_take_types_at_run_time`。BUG-0072 の内部エラーも
      この E1240 になる (BUG-0072 は開いたまま。現象・修正案・`many a : _` の経路をチケットに書き足し、題を直した)。
    - `many a : _` は E1240 を見逃していた: 検査が `_` の解ける前だった (Stage B で開いた経路で、BUG-0072 と同じ内部エラー)。
      頭を検査した後に、解けた種で検査する。E1240 の後は変数を消去して使う所で再び報告しない。案内に種を示す
      (``declare it `implicit a : Type` or `erased a : Type` ``)。`fail/type/impl_many_wildcard.cirka`・
      `impl_variables_of_types_are_erased`。
    - legacy の導出したインスタンスで、`data` の仮引数が見えている大域の名前と同じ (`data Box id = MkBox id deriving (Show)`) とき、
      頭は大域の名前 `Prelude.id` のままで、宣言した変数 (Stage B) が頭に現れないので E1210・E1256 が `deriving` の所に増えていた
      (以前から拒否されるプログラム)。`impl_head_legacy` は `deriving` が宣言する変数 (種のないもの) を局所の名前にして大域の
      名前を隠す (`effect` の Π の束縛子と v2 と同じ)。プログラムは両方の構文で通る。legacy で利用者が書いた `impl {a : K} ->`
      は変えていない。`run/v010/generated_param_names.cirka` (legacy。`deriving` と `effect` の仮引数 `id`)・
      `derived_instances_declare_the_parameters_of_their_types`。
    - 文書: 設計判断 3 の本体のない `fn` から `effect` の操作を除いた (角括弧は E1122 なので、型変数は `effect` の仮引数だけ)。
      設計判断 21 の「生成するコードで legacy の名前解決の結果と TT は変わらない」に大域の名前と同じ名前の仮引数の例外を、
      `[implicit x : _]` に「関数と構築子では」(`impl` は `[erased x : _]`) を、1 ビットが `impl` の変数の見える範囲も決めること
      を書いた。設計判断 5 に変数の見える範囲 (v2 と legacy の違い)・種が前の変数の `implicit`・E1240 を書いた。
    - 計測: 修正の前 (0d55372) と後のバイナリで、`tests/cirkalang` のすべての `.cirka` (構文だけのテストを除く 269 本。v2 は
      見出しのとおり) の `cirka check --dump=rn,tt` の診断・終了コード・rn・TT を比べ、違うのは新しい 4 つのテストだけ
      (`impl_kind_vars`・`impl_type_at_runtime`・`impl_many_wildcard` は以前は内部エラー、`generated_param_names` は以前は型
      エラー)。
    - 見つけた既存の問題 (BUG-0076 に起票した。直していない): 関数でも、種が型の変数の仮引数を多重度 ω にして型で使うと (v2 の
      `fn f[implicit k : Type, many a : k]` を `P Type Int` で、legacy の `h : (k : Type) -> (a : k) -> Int` を `h Type Int` で)、
      型を実行時に渡して同じ Core Lint の内部エラーになる (FEAT-0305 の前から。関数の適用には E1240 の検査がない)。
- §9.1 の未決事項の確定 (12-cirkalang.md §9.1 の設計判断 2・3・7・22・23・24、未決事項 1–17・21、ADR-151 に 1 文を追記):
  - 加えた構文 (いずれも v2 のパーサ `parser_v2.rs` だけの変更で、既存の AST を作る。legacy のパーサ・AST・共通の
    `check_effect_ops` は変えていない):
    - 宣言のブロック (`data`・`trait`・`impl`・`effect`・`tests`・`extern` とその `enum`・`struct`・`union`) の最後の項目の `;` を
      省ける (`data T { A; B }`)。トップレベルは従来どおり必須 (回復の手がかり)。項目の間の `;` も必須で、診断は変えていない。
    - `fn … do { … }`: 本体が 1 つの `do` なら外側のブロックを省く。関数・`trait` の既定・`impl` のメソッド・テスト・借用・`if` の
      枝で書ける (`rewrite` の本体と `match`・`with` の選択肢は変えない)。`fn … = do { … }` は「expected `{` or `;`」のまま、`=` を
      省く案内を加えた。extern の関数の `do` の本体は E1007。
    - `borrow x as a in r { … }` / `borrowIO`: 領域に名前を付ける (`borrow x (\r, a => e)`)。`in _` は E1002 (`in _` を省く案内)、
      `in {` は 1 つの E1002 で名前のない形として読み続ける、本体がブロックでなければ E1002 (legacy の `in e`)。
    - `effect` の操作の仮引数の名前はラベル: 操作の型は名前のない引数の型 (`fn tick(n : Int) -> ()` は `tick : Int -> ()`)。
      後の仮引数の型 (名前だけの仮引数を含む)・結果の型・`requires`・`ensures` でラベルを使うと E1122 (使った所とラベルを示す)。
      探索は Π・ラムダ・`let`・パターン・`<-`・部分集合型の束縛子による隠蔽を考える (`mentions`)。多重度・`refined`・角括弧は
      従来どおり `check_effect_ops` の E1122 で、その案内の文言を変えた。
    - `ensures (r => p)`: `r` は結果を名付け、`ensures (\r => p)` と同じ AST。`ensures` の引数の中だけで、`(` の後が名前か `_` で
      その後が `=>` のとき。ほかの所の `x => e` は制約の矢印のまま。`ensures` の後の `(` がなければ `ensures (r => p)` を案内する。
  - 導入しないもの (設計判断 24): `f(x, y)` の多引数の呼び出し・単一の式の関数 `fn f(…) -> R = e;`・複数の名前の束縛子と
    シグネチャ・ブロックコメント。未決事項は 1–7・11・14 を確定、8–10・12 を Phase 1-4、13・15・16 を Phase 1-3 に送り、17 は
    変えない。Phase 1-3 の `cirka fmt` が出力する正規の形 (ラベルは AST に残らない) を未決事項 21 に加えた。
  - 設計 (調査) からの変更: ラベルの使用は角括弧の項目を探さない (角括弧は仮引数より前で、ラベルを参照できない。操作では
    E1122)。名前が `_` のラベルは探さない。設計判断の番号は 22–24 (調査の案の 19–21 は既に使われていた)。実行テストは調査の
    案の 1 本ではなく、legacy の版と同じ出力・同じコストを確かめる組にした。
  - 見つけて直した既存の問題: `lib/cirkalang/core/Data/Borrow.cirka` のコメントが legacy の糖衣 `borrow x as a in e` を
    `borrow x (\r, a => e)` と書いていた (実際は `\_`)。
  - 計測: 新しい形は対応する長い形・legacy の形と同じ AST になる (`parse-v2/settled_forms.cirka` と legacy の版の AST が同一、
    `parse-v2/contracts.cirka` の AST は正規の形にしても変わらない)。実行テストの組は -O2 で同じコスト (`same-cost-as`)。
  - 互換性 (v0.1.0 の CHANGELOG に載せる): v2 だけの緩和。以前は E1122 だった名前付きの操作の仮引数と、E1002 だった宣言の
    ブロックの最後の `;` の省略・`fn … do`・`in r` を受け付ける。`ensures (r => p)` は以前は制約の矢印として読まれ、`r` が E1101
    になっていた。v2 の診断の案内 (`ensures` の `(`・借用の `as`・操作の仮引数の E1122) の文言が変わった。
  - テスト: `cirkalang-syntax` の `parses_the_forms_settled_in_phase_1_2`・`misuses_of_the_settled_forms` と既存のテストの更新、
    `parse-v2/settled_forms.cirka` (同じ AST の `parse/settled_forms.cirka`)・`parse-v2/contracts.cirka`、
    `fail/syntax-v2/settled_forms.cirka`・`missing_semi.cirka`・`effect_ops.cirka`、`run/v010/settled_forms.cirka` と
    `settled_forms_legacy.cirka` (宣言のブロック・ラベル・`do` の本体・`in r` の注釈・`ensures (r => …)`・効果)、v2 のパーサの
    題材 (`SAMPLES`) と fuzz の字句。
  - レビューの指摘で直したこと (12-cirkalang.md §9.1 の設計判断 3・24 と未決事項 13 も直した):
    - 本体のある `effect` の操作に名前付きの仮引数があると、本体の E1122 (「an effect may contain only the signatures of its
      operations」) に加えて、仮引数に「the arguments of an operation are plain values」の E1122 が出ていた。その案内
      (`fn op(x : A, y : B) -> R;`) は書いた形そのもので、名前のない仮引数には本体のある `fn` の E1005 (名前を付ける案内) が
      出るので、名前を付けると今度は付けるなと言われた。ラベルを変換するのが本体のない操作だけだったため (この項目で案内の
      文言を変えて矛盾した)。操作のシグネチャは本体の有無によらず同じ規則で検査する: `effect_labels` はラベルの使用だけを探し、
      `fn_type` (`labels`) が型から名前を除いて節のパターンには残す。名前付きの仮引数と本体だけの操作は本体の E1122 だけになり、
      多重度・`refined`・ラベルの使用の E1122 は本体があっても出す。本体のない操作の AST は変わらない。
      `misuses_of_the_settled_forms` (直す前のパーサでは失敗する)・`fail/syntax-v2/effect_ops.cirka`。
    - 設計判断 24 の見出しが「いずれも今の診断が案内する」としていたが、`cirka check --syntax=v2` で正しい形を案内するのは
      `fn f(…) -> R = e;` (E1002) と `(x, y : A)` (E1005) だけだった (`f(x, y)` は組が見つかる E1200、ブロックコメントは
      「expected a declaration」、`(x y : A)` は「expected `)` or `,`」、`fn put, replace(…)` は引数のない関数の案内、`ensures`
      の外の `x => e` は E1101)。見出しと各項目に今の診断を書き、`fn put, replace(…)` と `(x y : A)` を未決事項 13 の候補に
      加えた。
    - ラベルの探索 (`mentions`) の束縛子の経路の多くにテストがなかった (`binds` が常に偽でも、部分集合型の束縛子を無視しても
      テストが通った)。部分集合型・`let`・`match` のパターン・`<-` (変数とパターン) が隠す場合 (エラーなし。型だけの形と同じ
      AST) と、型を書いたラムダと `let` の束縛子の型・逆引用符の演算子・束縛子の有効範囲の外 (`match` の対象・`<-` と `let` の
      右辺) での使用 (使った所に E1122 が 1 つ) を加えた。探索の経路を 1 つずつ壊した 10 通りの変異は、どれも
      `cirkalang-syntax` のテストで失敗する。
- v2 の `requires` (12-cirkalang.md §9.1 の設計判断 25・未決事項 22–25、13-verification.md §3.4、ADR-156):
  `requires (p)` は最後の明示的な仮引数を洗練せず、消去される暗黙の仮引数 `{0 requires$ : {u$ : () | p}}` を `p` が名を挙げる
  最後の仮引数の後 (角括弧より前には置かない。仮引数のない関数では唯一の仮引数) に加える。推敲器はこの型の暗黙の引数を推論せず、
  適用ごとに印 `primRefine` 付きの `()` を渡すので、`p` は部分集合型の義務と同じく評価・Z3 で示され、本体は `p` を仮定する。
  名前解決・TT の項・lowering は変えていない。legacy の `requires` は変えていない (legacy のテストの期待値はそのまま)。
  - 実装: `cirkalang-syntax` (`preconditions`・`with_preconditions`・`requires_at`・`names_in`: 仮引数の位置の決定と E1008)、
    `cirkalang-elab` (`insert_implicits` の事前条件の場合・`prove_precondition`、`RefineSite` に `precondition` (事前条件の
    印)・`callee` (分かれば関数の名)・`erased` (印が消去される所にある)、型の表示 `{requires p} ->`、関数の値の型エラーに
    ラムダの案内、単一化で事前条件を述語で比べる `Ev::unify_preconditions`)、`cirkalang-check` (診断の言い方「the
    precondition of `f`」・「the precondition `p`」、`check` での適用の前の正格な `let pre$ = checkContract {()} p msg () in
    …`、実行時に消去される変数を使う検査の E0501 (`runtime_erased`)、述語の中の印を位置 (`Place`) で決める)。
  - 未決の問いへの答え (調査の案のとおり): 位置は A2 (名を挙げる最後の仮引数の後。結果の関数型の中には置かない)、`requires`
    ごとに 1 つの仮引数、`check` は呼び出し側で検査 (関数の入口ではない)、仮引数のない関数は使う所ごとの義務 (CAF のまま)、
    `main`・`trait` のメソッド・`effect` の操作の `requires` は E1008 (`ensures` と部分集合型はそのまま: BUG-0073)、消去される
    変数の検査は E0501、名を挙げる仮引数を渡さない関数の値の型エラーに案内を付け、`requires$` の束縛子を読める形で表示する。
  - 調査の設計からの変更: `RefineSite` に `callee` に加えて `erased` (印が消去される所 (型・消去される引数・`let 0` の値) に
    あり、事前条件では適用がそこにある) を持たせた。消去される変数の E0501 は消去されない印だけに出す (消去される所の印は
    検査ごと落ちる。BUG-0075 と同じく W0507 は出る)。E0501 は、述語が呼び出し側の多重度 0 の変数を実行時に使うときだけにした
    (調査の案は述語に現れるか。型・消去される引数・`let 0` の値の中での使用と、消去される値の枝 1 つの分解は検査のコードに
    できる。枝を選ぶ照合はできない: 下のレビューの指摘への対応)。
    そのため検査器の Walker は多重度だけでなく局所の変数の型も持つ (`Local`。調査の案は `Facts.mults`)。
  - 診断の例: E0501「the precondition of `Main.clamp` does not hold: `5 <= 1`」、「cannot prove the precondition of
    `Main.clamp`: `n <= 0`」(案内「check the arguments, add a condition (`if`), or require it of the caller (`requires`)」)、
    W0507「checked at run time: cannot prove the precondition of `Main.clamp`: …」、実行時「contract violated in
    `Main.main`: precondition of `Main.clamp`: 10 <= n」、E0501「the precondition of `Main.pick` cannot be checked at run
    time: it uses the erased `m`」(以前は lowering の内部エラー。洗練型の値の検査も同じ E0501 になった)。
  - 計測: `contracts/requires_v2.cirka` (`clamp`・順序の違う仮引数 (`above`。レビューの指摘で加えた)・仮引数のない関数・
    部分適用・消去される最後の仮引数・線形の最後の仮引数・構造的な再帰) と、`requires` の行だけをコメントにした
    `requires_v2_none.cirka` の MIR と LLVM IR が、`--contracts=off` の -O0 と -O2 で同一
    (`cirkalang_preconditions_cost_nothing`。ホストで確かめた)。`verify` の半分は Z3 が要るのでホストでは飛ばされる。`check`
    では示せない事前条件だけが検査になる (`cirkalang_preconditions_checked_at_run_time`)。
  - Z3 が要るテスト (`verify/pass/requires_v2.cirka`・`verify/fail/requires_v2.cirka`・上の `verify` の半分) はホストに Z3 が
    ないので実行していない。`verify/pass` の出力は `--contracts=check` の実行で、`verify/fail` の期待する診断は Z3 のない
    検査器の言い方から作った (反例の値は手で求めた)。Docker の中で確かめ、違えば `CIRKA_BLESS=1` で直す。受け入れ条件の
    「複数の仮引数にまたがる `requires (lo <= hi)`」は、その確認の後にチェックする。
  - 互換性 (v0.1.0 の CHANGELOG に載せる): v2 の `requires` の意味が変わった。後の仮引数を使う述語・仮引数のない関数・最後の
    仮引数が消去されるか線形の関数に書け、部分適用が義務を持つ。名を挙げる仮引数を渡さない関数の値 (以前は義務のないまま
    通った) は E1200 で、ラムダに書く。`trait` のメソッドの `requires` (以前は内部エラー)・`effect` の操作の `requires`
    (以前は最後の仮引数の洗練の E1122 など)・`main` の `requires` (以前は「`requires` needs a parameter」) は新しい言い方の
    E1008。v2 の型の表示に `{requires p}` が現れる。両方の構文で、多重度 0 の `()` の洗練の暗黙の引数は適用ごとの義務になる
    (以前は推論できず E1210)。`check` で消去される変数を使う検査は E0501 (以前は内部エラー)。
  - 見つけた既存の問題 (起票した。直していない): BUG-0073 (`trait` のメソッドの部分集合型・`ensures`・legacy の `requires` が
    内部エラーか誤った E1200、legacy の `effect` の操作の `requires` が E1121)、BUG-0074 (洗練された仮引数の関数を洗練のない
    関数の値として使うと義務が生まれない。`map (divNZ 10) xs` が 0 で除算し、`map (A.index arr) is` が範囲外を読む)、
    BUG-0075 (`check` が消去される引数の洗練を W0507 で知らせて検査しない)。
  - 見つけた既存の制限 (起票していない。12-cirkalang.md §9.1 の未決事項 25): 尺度の検査は事前条件を仮定しない。
    `verify/pass/requires_v2.cirka` の `sumTo` は `if (n <= 0)` で止める。
  - テスト: `cirkalang-syntax` の `requires_is_a_precondition_of_the_function` と既存のテストの更新、`parse-v2/requires.cirka`・
    `parse-v2/contracts.cirka` (legacy と同じ AST ではなくなったので `same-ast-as` を外した)、`fail/syntax-v2/contracts.cirka`
    (E1008)、`cirkalang-elab` の `preconditions_are_proved_where_functions_are_applied`、`cirkalang-check` の
    `preconditions_are_proved_where_functions_are_applied`・`unproved_preconditions_are_checked_before_the_application`・
    `checks_cannot_use_erased_variables`、`run/v010/requires.cirka`、`fail/refine/precondition_v2.cirka`・
    `precondition_partial_v2.cirka`、`verify/pass/requires_v2.cirka`・`verify/fail/requires_v2.cirka` (Z3)、
    `contracts/requires_v2*.cirka` と上の 2 つの統合テスト。
  - レビューの指摘への対応 (8 件。すべて再現してから直した):
    - 消去される値で枝を選ぶ述語 (`if`、枝が 2 つ以上か既定の枝のある `match`) を、消去される変数を実行時に使うものとして
      E0501 にした。lowering の `erased_case` は消去される値の照合の最初の枝だけを残すので、以前は `check` の検査が最初の枝
      だけを試した (壊れた事前条件を通すか、正しいプログラムを止めた)。枝 1 つの分解は検査できるまま (`pickBox`)。
      12-cirkalang.md の「消去される値を照合する (`match`) だけなら検査できる」とこの票の同じ記述を直した。
    - 述語の中の印 (他の関数の事前条件・洗練の中の洗練) を、印の場所ではなく位置 (外側の印の場所の並び、`Place`) で決める。
      場所は述語を書いた所 (型の中) で作られるので消去されるものとされ、E0501 を飛ばして外側の検査に入り、lowering の内部
      エラーになっていた (v2 と legacy)。外側が実行時に検査される所でだけ検査し、消去される変数を使えば E0501 (外側の適用に
      副ラベル)。メッセージは外側の印の定義を示す (以前は署名の定義)。`Checked::unproved` と `insert_checks` は位置で引く。
    - 単一化は `subsetOf () p` を `()` に展開して事前条件の違う関数を同じ型にしていた (`if (c) { strong } else { weak }`・
      `[weak, strong]` が通り、`strong` の事前条件を誰も示さなかった)。多重度 0 の暗黙の仮引数の事前条件は述語で比べ、事前条件
      でない型とはメタ変数のときだけ単一化する (E1200、注「functions with different preconditions have different types」と
      ラムダの案内)。定義を展開して読み戻す型は事前条件を書いたまま保つ (`with` の目標がこれに依る。保たないと `with` の枝の
      事前条件の関数が目標と単一化しない)。
    - 事前条件の印は、適用の頭が宣言した型にその仮引数を持つ名前の関数のときだけ関数の名を持つ (`id clamp 5 1 3` は
      「the precondition of `Prelude.id`」、局所の関数は変数の名、ほかの頭は項の表示になっていた)。ほかは述語で示す
      (「the precondition `5 <= 1` does not hold」、実行時「precondition: p」)。
    - ラムダの案内を、両方が関数型で、仮引数を順に比べて最初に違うのが事前条件のときだけ付ける (`putStrLn clamp` や仮引数の
      型の違いにも付き、展開した型の注を隠していた)。
    - テスト: `verify/pass/requires_v2.cirka` の `share` は評価が `cap /= 0` を決めていたので事前条件に依っていなかった。
      `cap` を評価も Z3 も値を知らない `ord 'd' - 96` にし、使用を条件の下に置いた (ホストの `--contracts=check` で、本体と
      使用の義務が評価では決まらず Z3 に回ることを確かめた。Z3 での確認は Docker で)。角括弧の仮引数だけを挙げる事前条件
      (`vlen[implicit a, erased n](v : Vect n a) requires (natToInt n > 0)`) の否定 (`fail/refine/precondition_v2.cirka`) と
      証明 (`run/v010/requires.cirka`) を加え、`check` の検査の失敗は終了コード 1 で、ネイティブでも同じことを確かめる。
    - 計測のプログラムに順序の違う仮引数 (`above`) を加えた。BUG-0073 の E1008 のテストの名を直した。
    - テスト: `cirkalang-check` の `checks_cannot_choose_branches_by_erased_values`・
      `checks_in_predicates_are_decided_where_they_run`・`preconditions_of_unnamed_functions_are_named_by_their_predicates`、
      `cirkalang-elab` の `preconditions_are_part_of_function_types` と `preconditions_are_proved_where_functions_are_applied`
      の更新、`contracts/requires_v2_erased.cirka`・`refine_erased.cirka` (`cirkalang_checks_cannot_use_erased_variables`)・
      `requires_v2_check.cirka` の入れ子の検査、`fail/refine/precondition_value_v2.cirka`・`precondition_types_v2.cirka`・
      `precondition_callee_v2.cirka`。
  - Docker での確認 (29ed411。受け入れ条件の手順) で 3 件が失敗した。どれもテストの誤りで、Z3 の答えは正しい (検査器・
    推敲器は変えていない。テストだけを直した):
    - `contracts/requires_v2.cirka` の `count` (`requires (k >= 0)` で `count rest (k + 1)`) と `verify/pass/requires_v2.cirka`
      の `sumTo` (`requires (acc >= 0)` で `sumTo (n - 1) (acc + n)`) は、`Int` がラップするので (spec-v0.0.4.md §3.2、
      BUG-0018、ADR-082) 再帰呼び出しの事前条件が成り立たず E0501 だった (反例 `k = 9223372036854775807`、`acc = 1,
      n = 9223372036854775807`)。`count` は `k` をそのまま渡して結果に 1 を足す (`count rest k + 1`。`requires_v2_none.cirka`
      も同じ行に直した)。`sumTo` は事前条件を `n >= 0` にし、再帰呼び出しで `if` の条件 (`n > 0`) の下で `n - 1 >= 0` を示す。
      どちらも出力は変わらない。
    - `cirkalang-check` の `checks_in_predicates_are_decided_where_they_run` は、Z3 があると `c1` の `f` の事前条件
      `1 <= primDivInt (g 5) 1` が示される (Z3 への翻訳は `g 5` を 5 に評価し、除算を知っている。評価は除算を計算しない) ので、
      示せない事前条件が 3 つでなく 2 つになった。述語を評価も Z3 も知らない `primAndInt` にして、Z3 の有無によらず、`c1` では
      `f` の事前条件だけを、`c2` では中の `g` の事前条件も検査することを確かめる。
    - `cirkalang_verify` の `verify/fail` の半分は `verify/pass` の失敗で実行されず、`workspace` のテストも `cirkalang` の失敗で
      実行されなかった。
    - ホストでの確認: Docker のイメージの `z3` (Ubuntu 24.04 の 4.8.12) と同じ版の libz3 がホストにあるので、台本
      (`-in -smt2 -t:N rlimit=N`) を `Z3_eval_smtlib2_string` で評価する `z3` の代わりの小さなプログラムを作り (git 管理外)、
      `CIRKA_Z3` に指定した。修正の前は Docker の 3 件を反例の値まで同じに再現した。修正の後は、それで `cirkalang-check` の
      単体テスト・`cirkalang_verify` (pass 12・fail 8。`verify/fail/requires_v2.stderr` は書いたとおり)・
      `cirkalang_verify_libraries`・`cirkalang_preconditions_cost_nothing` (`verify` の半分を含む)・
      `cirkalang_preconditions_checked_at_run_time` が通り、Z3 なしでも通る。Docker での再確認はこの後で、受け入れ条件の
      「複数の仮引数にまたがる `requires (lo <= hi)`」はその後にチェックする。
- 型の前方参照 (12-cirkalang.md §9.1 の設計判断 26・未決事項 26、13-verification.md §3.4、ADR-155): 関数の型 (シグネチャ・
  洗練型・契約) は、プログラムのどこで宣言した関数も使える (両方の構文)。推敲器だけを変えた (名前解決には使う場所付きの大域の
  名前を集める `rast::global_uses_in_expr` を加えただけ。パーサ・検査器・lowering は変えていない)。
  - 実装: `cirkalang-elab` の `elab/order.rs` (明示のスタックの Tarjan `sccs`、シグネチャのグラフ `sig_graph`、循環
    `SigCycle`、本体のグラフ `body_graph`、出力を項目の順に戻す `in_item_order`)。`Elab::run` はシグネチャと本体を強連結成分の
    順に推敲し、シグネチャの診断と、本体が加える TT の定義の順 (`prog.order`)・診断・`erased_uses`・`demanded` を項目の順に
    戻す。型の分からない大域は `unknown_global` が、E1121 (推敲の段 `Phase` ごとの文)・E1123 (`sig_owner` の循環。循環ごとに
    1 度)・何も出さない (前に誤りがあるとき)・内部エラーに分ける。
  - 未決の問いへの答え (指示のとおり): 循環は新しいコード E1123、本体も依存の順に推敲する、出力 (シグネチャの段の診断も) を
    項目の順に戻す、E1121 の文を改める、自身を使う契約も E1123、定義が要るシグネチャの制限は残す (E1200 に注を加えた)、v0.0.6
    のテスト `fail/refine/used_before_signature` は `run/v010/used_before_signature.cirka` (`-- requires: z3`) に移し、legacy
    の失敗のテストは循環のテスト (`fail/refine/signature_cycle.cirka`) で保つ。
  - 調査の設計からの変更:
    - 本体のグラフに、その前の最後の `trait`・`impl` への辺 (`trait`・`impl` どうしは鎖) と、`data` の節点 (構築子の不変条件が
      使う関数への辺) を加えた。インスタンスの探索は見つけた実装を名で挙げないので、型で後ろの関数を計算するために前に動いた
      本体が、ソースの順なら見えた実装の定義を見失う。構築子の不変条件が使う関数も、構築子を使う本体からは名で見えない。
      (ここに書いた「`moved_bodies_see_the_implementations_before_them` は辺がないと E1200」は誤りで、そのテストは辺がなくても
      通った。レビューで辺が要るテストに置き換えた: 下の「レビューの修正」。)
    - E1123 の主ラベルは使う側から「the type of `lo` uses `hi`」(設計の案の文は向きが逆だった) にし、経路のほかの使用を
      副ラベルにした (使う場所は `rast::global_uses_in_expr` で集める)。
    - E1121 は設計の案の 1 つの文 (関数の型より前の宣言) ではなく、段ごとに分けた: データ型の型と構築子の型はソースの順に
      検査するので、前のデータ型の型で後のデータ型を使う・前の構築子の型で後の構築子を使うのは、宣言を動かせば直る
      (「`B` is used before its declaration」と移動の案内)。データ型の型・型の別名の中の構築子と関数、primitive・extern の
      関数の型の中の名前、ほかの宣言の型の中の関数は、それぞれの文にした。そのため真偽値 `decls_done` の代わりに段
      (`Phase`: データ型・primitive と extern の関数・構築子・`impl` の頭・関数) を持つ。
    - シグネチャの中で関数の定義が要る E1200 に、注「the types of functions are checked before the definitions of
      functions, so `plus` is not computed here」を付けた (シグネチャの推敲中に、不一致の型が本体の分からない関数を名で挙げる
      とき)。既存のテストの期待値は変わらない。
  - 計測 (変更の前後の比較。ホスト): 変更前のコミット (45dc5d8) を `git worktree add --detach` で別に作ってビルドした `cirka`
    と変更後の `cirka` で、`tests/cirkalang/run/**` (両方の構文)・`contracts/**` (既定・`--contracts=check`・`off`)・
    `verify/pass/**` と、ライブラリのすべてのモジュール (`core`・`std`・`vulkan`・`linalg`) を取り込むプログラムの 159 の
    構築の `--dump=core,core-opt,mir-opt,tt` と `--emit=llvm` を比べた (Z3 はホストの libz3 の代わりのプログラム)。Core・
    最適化後の Core・MIR・LLVM IR・診断・終了コードはすべて同一。TT の違いは洗練型の印の場所の番号 (`primRefine` の第 2
    引数) だけで、番号を伏せると 158 のファイルがすべて同一 (後ろの関数を本体で使うライブラリの関数 (`Data.Array.generate`
    が `generateFrom` を使うなど) が先に推敲され、番号の振り方が変わる。番号は印を引くためだけに使う)。`fail/**` と
    `verify/fail/**` の 105 のプログラムの `cirka check` の診断も、移した `used_before_signature` のほかは同一 (E1200 の注を
    加えた後も同じ)。比べた後に、変更前の worktree とそのビルドは消した。
  - 計測 (コンパイルの時間。ホストの `cirka check`、7 回の最短): ライブラリのすべてのモジュールを取り込むプログラムが 9.14 秒から
    9.22 秒 (+0.8%)、`run/v007/string_search_paths.cirka` が 0.450 秒から 0.457 秒、`run/v010/settled_forms.cirka` が 0.407 秒
    から 0.410 秒。どれも 2% 以内 (2 つのグラフを作る分)。
  - ホストで `cargo test -p cirka-integration --test cirkalang` (26 の関数。Z3 は libz3 の代わりのプログラム) が通る (実行の
    テストは 119 が通り、libopenblas と glslc のない 3 つを飛ばす)。
  - 互換性 (v0.1.0 の CHANGELOG に載せる): 両方の構文で、関数の型が後で宣言する関数を使えるようになった (以前は E1121)。
    型が互いの関数を使う関数・型が自身を使う関数は新しい E1123 (以前は E1121)。E1121 の文が変わった (「`g` is used before
    its signature」から段ごとの文。レビューで、トレイトのメソッドも名指す文にした)。`trait` のメソッドの洗練が関数を使うと、
    内部エラーでなく E1121 (BUG-0073 の一部)。本体を依存の順に推敲し、単一化は高さの高い定義から展開する (以前に通った
    プログラムが通らなくなる例は、比較のプログラムとレビューの例にはない)。v0.0.6 のテスト `fail/refine/used_before_signature`
    (後の関数を使う契約が E1121) は通るようになったので、実行のテストに移した (古い版のテストを通し続ける規約の、意図した例外)。
  - テスト: `cirkalang-elab` の `order.rs` の単体テスト 6 つと、`declaration_order_is_free`・`signature_cycles`・
    `diagnostics_stay_in_item_order`・`declarations_use_what_is_elaborated_before_them`・
    `moved_bodies_see_the_implementations_before_them`・`v2_types_may_use_later_functions`・
    `types_of_functions_do_not_compute_with_definitions`・`trait_methods_cannot_refine_with_functions`、
    `run/v010/forward_refs.cirka` (v2。シグネチャ・洗練型・契約が後の関数を使い、義務は評価で決まるので Z3 なしで通る)・
    `forward_contracts.cirka` (v2、Z3)・`used_before_signature.cirka` (legacy、Z3)、
    `fail/refine/signature_cycle.cirka`・`signature_cycle_v2.cirka`、`fail/type/constructor_uses_function.cirka`・
    `trait_method_refinement.cirka`・`trait_method_refinement_v2.cirka`。出力の順を戻さないと `declaration_order_is_free` と
    `diagnostics_stay_in_item_order` (シグネチャと本体の両方の場合) が失敗することを確かめた (本体の鎖を外すと
    `moved_bodies_see_the_implementations_before_them` が失敗するとも書いたが、そのときのテストは鎖がなくても通った。レビューの
    修正で置き換えたテストは失敗する)。Z3 が要る 2 つは、ホストの libz3 の代わりのプログラムで通ることを確かめた (Docker での
    確認はこの後)。
  - 見つけた既存の問題: BUG-0073 の一部 (メソッドの洗練が関数を使うと TT Lint の内部エラー) を直した。`data_cons` が、構築子を
    `refined_cons` でもう一度推敲するために捨てる E1121 を、メソッドの型を一回目の型から作る `trait` の辞書の構築子でも捨てて
    いた (別のコミット)。
  - レビューの修正 (2026-12-10、項目 2 のレビューの 8 件。設計判断 26・未決事項 26、ADR-155 を合わせて直した):
    - 展開の順 (重大): 本体を依存の順に推敲すると、本体が後ろの関数を呼ぶだけの以前に通ったプログラムが E1200 になった。
      `double n = twice n` のもとで `evenLen (dup xs)` の `double ?n =? twice n` を、単一化が両方の定義を一度に展開して `?n` と
      `n` で止まった 2 つの `match` の比較にしたため (`twice` が定義済みのときだけ。変更前も `twice` を前に宣言すると同じ E1200
      で、結果が宣言の順に依っていた)。定義に高さ (本体が名を挙げる定義の高さの最大 + 1。`tt::Program::heights`、
      `Elab::define`) を持たせ、合わない 2 つの定義は高い方だけを先に展開する (Lean・Coq の lazy delta reduction。同じ高さなら
      両方)。`run/v010/unfold_order{,_v2}.cirka` (`twice` が前と後の両方、もう 1 つの例 `f x = g x` も) と単体テスト
      `unification_unfolds_the_higher_definition_first`。そのため「後の関数を使えるようになっただけ (緩和だけ)」という互換性の
      説明は、本体が後ろの関数を使うプログラムでは成り立たなかった。直した後は、レビューの例と比較のすべてのプログラムで、
      変更前に通ったものはすべて通る。
    - 推論する組の中の循環 (重大): 型の循環の最初の使用が推論する組 (`let p = (hi x, 0)`) にあると、組をまず型の組として推敲
      して診断を捨てる所で、1 度だけ出す E1123 が捨てられ、誤りの項が残った (TT Lint の内部エラー)。E1123 は型の分からない
      使用のたびに出し (推敲がその誤りを数える)、`run` が循環の型を推敲した後に最初の 1 つだけを残す。
      `fail/refine/signature_cycle_tuple{,_v2}.cirka` と `signature_cycles` の単体テストの組の場合。(循環を推敲の前に静的に報告
      し、使用では何も出さない案は採らない: 推敲がその誤りを数えなくなり、誤りの項の後の扱いが以前の E1121 と変わる。)
    - `impl` と関数の成分 (重大 1・軽微 2): 関数・`trait`・`impl` の本体は項目の順でその前の最後の `trait`・`impl` に依存する
      ので、関数は同じモジュールの `impl` の後に来て、`impl` (や既定のメソッド) とそれが使う関数が 1 つの成分になり、成分の中は
      項目の順だったため、`impl` が使う関数は後ろの関数の定義で計算できなかった (`vappend` が後ろの `plus` を使う E1200)。
      成分の中で `trait`・`impl` を先に項目の順に (以前と同じ)、関数を互いの依存の順に推敲する (`order::component_order`)。
      `data` は何も推敲しないので最後の `trait`・`impl` への辺をやめた。設計書の「ソースの順」は「項目の順」(各モジュールで
      `data`・`trait`・`impl`、その後に関数) に直した。`run/v010/impl_uses_later_functions{,_v2}.cirka`、単体テスト
      `functions_that_implementations_use_compute_with_later_functions` (成分の順がないと失敗) と、辺が要る例に置き換えた
      `moved_bodies_see_the_implementations_before_them` (前の `impl` と構築子の不変条件が、後の `impl` のメソッドで型を
      計算する関数を使う。辺がないと失敗)。採らなかった案: 名で挙げたトレイトの実装だけに辺を張る (`impl` も後ろの関数で計算
      できるが、リテラルの `fromInt`・`do` の `>>=`・制約を持つ関数の呼び出し・シグネチャに焼き込まれた辞書のように名で挙げずに
      探索する実装を見失い、以前に見えた実装の定義が見えなくなりうる)。残る制限: `impl` のメソッドと既定のメソッドは同じ
      モジュールの関数の定義で計算しない (以前と同じ)。関数が成分の `impl` を通してだけ届く定義は関数の順を決めない。
    - 診断の順 (軽微): 設計判断 26 の「どのプログラムでも診断はソースの順」を「診断の順は推敲の順によらず、段ごとに項目の順
      (シグネチャの診断が本体の診断より前。以前と同じ)」に直した。
    - E1121 の文 (軽微): 構築子・メソッド・操作の型でトレイトのメソッド (`>`・`==`・`+`) を使うのも E1121 なのに、注と案内が
      関数だけを言っていた。「functions and trait methods」と言い、関数の型では使えることを案内する。`impl` の頭は別の注
      (関数の型より前に検査する)。設計判断 25・26、13-verification.md §3.4、BUG-0073、テストの注釈を直した。
      `fail/type/trait_method_uses_function.cirka` (メソッドの洗練で関数)・`impl_head_uses_function.cirka` を加え、
      `trait_methods_cannot_refine_with_functions` にメソッドの場合を加えた。
    - `mentions_global` の文書の注釈がずれていたのを戻した (軽微)。
    - 計測 (レビューの修正の後。ホスト): 変更前のコミット (45dc5d8) を `git worktree add --detach` で作ってビルドした `cirka` と
      修正後の `cirka` (329d9be) で、同じ 166 の構築 (`run/**` の両方の構文・`contracts/**` の 3 つのモード・`verify/pass/**`・
      ライブラリのすべてのモジュールを取り込むプログラム) の `--dump=core,core-opt,mir-opt,tt` と `--emit=llvm` を比べた。両方で
      構築できる 159 の Core・最適化後の Core・MIR・LLVM IR・診断・終了コードはすべて同一。TT は 67 のファイルが違い、洗練型の
      印の場所の番号を伏せると 160 のファイルがすべて同一。変更前に失敗し修正後に通るのは、後ろの関数を型で使う
      `run/v010/forward_refs`・`forward_contracts`・`used_before_signature` と、新しい `impl_uses_later_functions{,_v2}` の 5 つ
      (`unfold_order{,_v2}` は変更前も通る。変更の後 (a6da1f3) だけが E1200 だった)。変更前に通って修正後に失敗するものはない
      (契約の 7 つの構築は両方で意図どおり失敗)。`fail/**`・`verify/fail/**` の 113 のプログラムの `cirka check` の診断は、
      循環の 4 つ (E1121 から E1123)・E1121 の文が変わった 2 つ・変更前は内部エラーだったメソッドの洗練の 3 つのほかは同一。
      レビューの例の 54 のプログラムでも、変更前に通ったものはすべて通る。比べた後に、変更前の worktree とそのビルドは消した。
    - 計測 (コンパイルの時間。`cirka check`、7 回の最短。変更前・変更の後 (a6da1f3)・修正後): ライブラリのすべてのモジュールを
      取り込むプログラムが 9.14・9.25・9.33 秒 (変更前から +2.0%)、`run/v007/string_search_paths.cirka` が 0.450・0.456・
      0.458 秒、`run/v010/settled_forms.cirka` が 0.409・0.411・0.414 秒。どれも 2% ほど (定義の高さを求める走査と成分の順)。
    - 確認: `cargo test -p cirkalang-elab` (55)、`cargo clippy -p cirkalang-elab --all-targets -- -D warnings`、`cargo fmt
      --all -- --check`、ホストで `cargo test -p cirka-integration --test cirkalang` (26 の関数。Z3 は libz3 の代わりのプログラム)
      が通る。新しいテストは Z3 を使わない。
- 完了の確認 (2026-12-10、9d9de37。Docker は別の checkout に対象のコミットを取り出し、専用の target で実行):
  - 受け入れの 4 つのコマンド (`cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・6 つの
    クレートの `cargo test`・`cargo test -p cirka-integration --test workspace --test cirkalang`) がすべて終了コード 0。
    クレートの単体テストは cirka 10・cirkalang-check 19・elab 55・lower 3・resolve 21・syntax 41、結合テストは cirkalang 26・
    workspace 4 (`dependency_direction`・`doc_links_resolve` を含む)。Z3 があり、Z3 を使うテストの飛ばしはない
    (`cirkalang_verify` の `verify/pass/requires_v2`・`verify/fail/requires_v2`、`cirkalang_preconditions_cost_nothing` の
    `verify` の半分 (-O0・-O2 の MIR と LLVM IR が契約のない版と同一)、`--contracts=check` の
    `cirkalang_preconditions_checked_at_run_time`)。
  - `scripts/ci.sh` 全体 (fmt・clippy・すべてのテスト・リークの検査。aCHC の結合テストを含む) が終了コード 0 (777 のテスト)。
  - 項目ごとの Docker の受け入れ: 項目 1 (cd71c4d)・5 (5fab853)・2 (9d9de37) は通過。項目 4 (2295a04) と項目 3 の 2 回目
    (45dc5d8) は、確認する側が先に戻ってログが途中で切れた (失敗ではない)。どちらのコミットも後の受け入れと全体の CI に含まれる。
    項目 3 の 1 回目 (29ed411) は Z3 で 3 つ失敗し (Z3 が証明できる除算を「証明できない」と数えた単体テスト、`Int` の溢れの
    反例がある再帰の事前条件の 2 つの題材)、テストの側を直した (83688ab・3c8fe27)。
  - `AGENTS.md` は main・ba67c11 のどちらとも差分がない。
- v0.1.0 の CHANGELOG (Phase 1-4) に載せる、legacy にも及ぶ変更: 後ろの関数を型・契約から参照できる (E1121 の一部が通り、循環は
  E1123。v0.0.6 の `fail/refine/used_before_signature` は `run/v010/used_before_signature` に移した)、変数の組への `case` は
  単一の変数への `case` と同じく変数を精密化する (ありえない選択肢は W1231、組の変数に依存する型を推論に頼っていた所は注釈が
  要る)、`partial` な関数の `case` は足りない場合で panic する、Nat のリテラルのパターンを分ける列だけで書き換える (修正)。
