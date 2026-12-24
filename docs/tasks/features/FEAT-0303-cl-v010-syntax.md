# FEAT-0303: CirkaLang v0.1.0 の AI-First 構文 (表層構文の刷新)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0263
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, ADR-151

## 概要

FEAT-0300 (v0.1.0 の仕様) の一部として、CirkaLang の表層構文を、人と AI (コードの生成・修正) が位置の揺れなく読み書きできる形に
刷新する。オフサイドルールをやめて明示のブロック `{ … }` と `;` にし、意味ごとに予約語と記号を分ける (関数の `fn`・場合分けの
`match`・多重度の `erased` / `lin` / `many`・暗黙引数の `[implicit …]`・洗練型の `refined(…)`・命題的等価の `===`)。

移行の間は構文のモード (`--syntax=legacy|v2`、`cirka.toml` の `syntax`、既定 legacy = v0.0.7 の構文) で両方を受け付ける。v2 の
パーサは既存の AST を作る。名前解決が構文から受け取るのはモジュールごとの 1 ビット (型の中の束縛されていない小文字の名前を暗黙引数に
するか。legacy はする、v2 は E1101) だけで、推敲・検査・Core への変換は構文を区別しない。Phase 1-2 (FEAT-0305) で推敲と検査を
両方の構文に共通の形で広げた (同じモジュールの後ろの関数への型・契約からの参照、変数の組への `match` を節と同じにコンパイル、
v2 の `requires` を関数全体の事前条件に)。v0.1.0 への版上げ (既定を v2 にし、`docs/design/cirkalang/spec-v0.1.0.md` と
`tests/workspace.rs` を更新) は Phase 1-4 で行う。以後の v0.1.0 の構文への改修は v0.1.X とする。

## 作業内容

- [x] Phase 1-1: 構文モードの切替・字句・レイアウトのバイパス・v2 パーサの基盤 (FEAT-0304)
- [x] Phase 1-2: 暗黙の束縛の廃止 (v2)・前方参照 (E1121 の緩和、循環は E1123)・`requires` の関数全体化・多引数の `match`・
      §9.1 の未決事項の確定 (FEAT-0305)
- [x] Phase 1-3: 健全性の修正 (BUG-0074)・AI 向けの診断の強化と JSON の出力・`cirkalang-fmt` と `cirka fmt --to-v2`・
      `cirka bindgen` の v2 の出力・`cirka test --syntax=v2` の結合テスト (FEAT-0306)。既存の題材の書き換えは Phase 1-4
- [x] Phase 1-4: 健全性の修正 (BUG-0080..0082)・ライブラリとテストの v2 への移行・v0.1.0 への版上げ (既定を v2 に、`spec-v0.1.0.md`、
      `tests/workspace.rs`、CHANGELOG) (FEAT-0307)

## 受け入れ条件

- [x] 既存の題材 (parse・run・fail) を v2 の構文で書いたものが同じ結果になる
      (根拠: 書き直しの前後で bench の 14 本と run の 134 テストの `-O2` の LLVM IR が同じ (差 0 行。FEAT-0307)。13 題材のゲートで、時間を測った行は `main` と出力が一致し IR の差分 0 行 (http-server は要求/s だけを比べた。bench-report.md「CirkaLang v0.1.0」)。GitHub CI の run 51152652665 (bb451a2、全ジョブが成功。ハーネス 2466 件が成功・失敗 0・スキップ 15、cargo のテスト 1016 件が成功・失敗 0・無視 4)で run・fail・verify が通る)
- [x] 移行の間、旧構文 (legacy) のテストが変わらず通る
      (根拠: `-- syntax: legacy` の印を付けて残した legacy のテストが、GitHub CI の run 51152652665 (bb451a2、全ジョブが成功。ハーネス 2466 件が成功・失敗 0・スキップ 15、cargo のテスト 1016 件が成功・失敗 0・無視 4)で通る)
- [x] テストを追加し `scripts/ci.sh` が通る
      (根拠: GitHub CI の run 51152652665 (bb451a2、全ジョブが成功。ハーネス 2466 件が成功・失敗 0・スキップ 15、cargo のテスト 1016 件が成功・失敗 0・無視 4)。fmt・clippy を含む)

## メモ

- 作業の段取りと分担 (Claude が実装と `main` へのマージ、Antigravity がレビューと次の段の指示) の資料は `docs/artifacts/agy-handoff/`
  (git 管理外) にある。
- Phase 1-2 で legacy にも及んだ変更 (v0.1.0 の CHANGELOG に載せる。詳細は FEAT-0305 のメモ): 型・契約から後ろの関数を参照
  できる (以前の E1121 の一部が通る。v0.0.6 の `fail/refine/used_before_signature` は `run/v010/` へ移した)、変数の組への
  `case` が節と同じく変数を精密化する (ありえない選択肢は W1231、型が組の変数に依存して推論に頼っていた所は注釈が要る)、
  `partial` な関数の `case` は足りない場合で panic する。
- Phase 1-3 の項目 1 (FEAT-0306) で legacy にも及んだ変更 (v0.1.0 の CHANGELOG に載せる。詳細は FEAT-0306 のメモ):
  - 洗練された仮引数・結果を持つ関数の値を、洗練の違う関数の型の所で使うと義務になる (BUG-0074): `map (divNZ 10) xs`
    (`xs : List Int`)・`map (A.index arr) is`・legacy の `requires` の関数の `map (safeDiv 10) ds`・束縛子に洗練を書いたラムダ・
    `let k : Int -> Int = divNZ 10`・結果を洗練した型の定義 `pos = neg` は、`verify` で E0501、`check` で W0507 と実行時の検査
    (以前は診断なしに通り、検査を除いた除算・配列の読み出しを検査なしに実行した)。別の洗練の関数の型の所での使用
    (`{d : Int | d > 0} -> Int` の所の `divNZ 10`) は含意を示す義務で、Z3 が要る。
  - 中の関数の型の洗練だけが違う型 (`List ({d : Int | d /= 0} -> Int)` と `List (Int -> Int)`) は E1200 (新しい注と案内)。
  - 型が後で洗練型と分かるリテラル (`g (id [0])`・`flip map [0] (divNZ 10)`) も洗練に照合する (以前は印がなかった)。
  - 多重度 0 でない仮引数に型を渡す適用、実行時の `let` に型を束縛する所 (`let t = Int in 1`)、`case` で型を照合する所
    (`case Int of …`) は、Core Lint の内部エラーではなく E1240 (BUG-0076)。
  - 関数の値の洗練だけが解く型の変数にトレイトの制約がかかると、洗練を落とした型を既定にする: `both (divNZ 10) (\d => d * 2) 5`
    (`both : (a -> Int) -> (a -> Int) -> a -> Int`) は E0501 (以前は通った。ラムダの束縛子に洗練を書けば通る。12-cirkalang.md
    §9.1 の未決事項 30)、`flip map [1 - 1] (divNZ 10)` は E0501 (以前は通り、0 で割った)。その型の変数に照合した、型の
    分からない値 (`map (divNZ 10) [5 - 5]` の `5 - 5`) は、以前と同じく洗練に照合する (E0501)。
  - 関数の型の中で片側だけ型の別名で書いた洗練 (`List (nz -> Int)` と `List ({d : Int | d /= 0} -> Int)`、`nz = {d : Int |
    d /= 0}`) は E1200 (以前は同じ型として通り、`check` でも検査なしに 0 で割った。BUG-0082)。
  - 洗練型を診断と `--dump=tt` で `{x : A | p}` と表示する (以前は `subsetOf A (\x => p)`)。
  - 洗練型を持つプログラムの -O0 の MIR・LLVM IR が `Prelude.primRefine` を呼ばない。-O2 はほとんど変わらない (コーパスの
    180 のうち 4 つで最適化の結果が変わった)。4 つは回帰ではなく、印を書かない同じプログラムと同じ最適化になったもの
    (`string_search_paths` は確保が 24.7% 減り、CPU 時間が 6.8% 減った。FEAT-0306 のメモの D12 の調査)。
- Phase 1-3 の項目 2 (FEAT-0306) で legacy にも及んだ変更 (v0.1.0 の CHANGELOG に載せる。詳細は FEAT-0306 のメモ):
  - `cirka`・`achc`・`bindgen` の `--error-format=human|json` (ADR-161)。`human` (既定) の出力は変わらない。
  - legacy のモードで v2 のファイルを読むと E1011 を 1 つ出す (以前は構文エラーの並び。ADR-163)。案内は構文を選ぶ所を示す
    (プログラムは `--syntax=` か `cirka.toml`、依存するパッケージはその `cirka.toml`、ライブラリは案内なし)。
  - 名前解決の案内 (両構文): ほかの言語の名前 (`i32`・`len`・`true`・`None`・`println`・`!=` など) の E1101 に案内が付き、
    `ensures` の外の `x => e` は `\` を案内する 1 つのエラーになる。`&` の案内は被演算子の前に付けた `&` (`length &xs`) にだけ
    付く (`x & 1` には付かない)。
  - 推敲の案内 (両構文): `f(x, y)` の E1200 に `f x y` の案内と提案、`zero()` の E1204 に `()` を消す案内。`case` と `do` の
    パターンの E1230 の案内は足す選択肢 (`P => …`・`| Nothing => …`) を示し、`partial` は欠けた場合が `panic` になる所でだけ
    示す (節の E1230 は変わらない)。E1240 の案内は `(0 a : …)`・`let 0 t = …` を示し (以前は「(multiplicity 0)」)、関数の値の
    洗練の E0501 の案内は `\d => if d /= 0 then … else …` を示す。事前条件の違う関数の E1200 の案内は関数・仮引数・ラムダを
    名で示す。表示が同じ二つの型の E1200 に注と案内が付く。
  - 同じコード・主な位置・文言の診断は 1 回だけ報告する (BUG-0085)。
  - `(\x => 1) 5` のように、リテラルの型の既定で型が同じになる適用が通る (以前は E1200。BUG-0083)。
- Phase 1-3 の項目 4 (FEAT-0306) で legacy にも及んだ変更 (v0.1.0 の CHANGELOG に載せる):
  - `cirka bindgen` の legacy の出力 (BUG-0084。以前はコンパイルできないモジュールを出力した): `deriving`・`decreasing` という
    名前のフィールド・引数は後ろに `_` を付け、その名前の C の関数は飛ばす (注釈)。型の中の可変長の関数型 (可変長の関数への
    ポインタのフィールド・引数・`typedef`) は `FunPtr () {- a variadic function type -}`。名前を変えたフィールドがほかの
    フィールドかそのアクセサ (`S.set_f`・`S.ptr_f`) と重なる構造体は、`_` を足して重ならない名前にする (`type`・`type_` は
    `type__`・`type_`、`x`・`set_x` は `x`・`set_x_`)。`vulkan_core.h`・`math.h` の出力は変わらない。
  - `cirka bindgen` の legacy の出力の名前 (BUG-0084、項目 4・5 のレビューの修正。以前はコンパイルできないモジュールを
    出力した): C の名前の `$` (clang が許す GNU 拡張)・ASCII 以外の文字は `_` にし (`f$g` → `f_g`、`été` → `_t_`)、型・定数・
    列挙定数の名前は先頭の `_` の後が数字なら `C_` を付ける (`_1abc` → `C_1abc`)。CirkaLang の名前にならない C の関数
    (`a$b`・`café`) は飛ばす (注釈)。構造体・共用体・列挙 `T` の構成子 `MkT` と同じ名前の型・定数・列挙定数があれば、後の
    宣言に `_` を足す (`typedef int MkPoint` の後の `struct point` は `Point_`)。関数ポインタの型の `dyn_T`・`wrap_T` は、同じ
    名前の C の関数があれば `_` を足す。`vulkan_core.h`・`math.h` の出力は変わらない。
  - `CIRKA_LIBCLANG` が空で `CIRKA_LLVM_VERSION` の libclang がなければ、`cirka bindgen`・`achc bindgen` は `CIRKA_CLANG` の
    LLVM の libclang を読み込む (BUG-0086。以前は「cannot load libclang」で終わった)。
- Phase 1-3 の項目 3 (FEAT-0306) で legacy にも及んだ変更 (v0.1.0 の CHANGELOG に載せる。詳細は FEAT-0306 のメモ):
  - `cirka fmt` がコマンドになった (以前は使い方の誤りで終了コード 2)。v2 のファイルを正規の形に整形し、`--to-v2` で legacy の
    ファイルを v2 に変換する。legacy のファイルは整形しない (E1013)。使い方の文 (`cirka --help`) に 1 行加わった。
  - v2 のモードで legacy のファイルを読んだときの E1011 に、案内「or convert it to the v2 syntax with `cirka fmt --to-v2`」が
    加わった (`tests/cirkalang/fail/syntax-mode/legacy_file_in_v2.stderr`)。legacy のモードの診断は変わらない。
  - legacy の字句解析・構文解析・名前解決・推敲と、その出力 (スナップショット) は変わらない。コメントの収集と、自動で束縛した
    型変数の記録 (`record_auto_bound`) は既定で行わない。v2 の構文は `fn borrow`・`fn borrowIO` と、それらの import を受け付ける
    (ADR-168。以前はエラーだった v2 のプログラムだけに関わる)。
- Phase 1-4 (FEAT-0307) で legacy にも及んだ変更 (BUG-0072・BUG-0073・BUG-0075・BUG-0080〜BUG-0082・BUG-0114・BUG-0117・BUG-0120・BUG-0121・
  未決事項 25・29 など) と、既定の構文・`edition`・ライブラリ・`cirka bindgen` の既定の出力の変更は、v0.1.0 の CHANGELOG に書いた (Phase 1-2・1-3 のメモの
  項目もそこに統合した)。
- 完了: Phase 1-4 は FEAT-0307 が done になり、受け入れ条件の 3 つにも根拠を付けた。
