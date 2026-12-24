# BUG-0080: データ型と `IO` の引数の中の洗練型が比べられず、洗練のない値が洗練された値として通る

- 状態: done
- 重大度: critical
- 発見箇所: FEAT-0306 (BUG-0074 の修正の設計)
- 関連: BUG-0074, BUG-0081, FEAT-0306, FEAT-0232

## 現象

データ型の引数の中の部分集合型 (`List {d : Int | d /= 0}`・`IO {r : Int | r > 0}`) は、洗練のない同じ型 (`List Int`・`IO Int`)
と区別されない。`List Int` の値を `List {d : Int | d /= 0}` の所に渡しても、`IO Int` の動作を `IO {r : Int | r > 0}` として
返しても、要素や結果についての義務がどこにも生まれない。受け取った側は洗練を仮定するので、証明済みとして検査を除いた演算
(`divNZ` の `primDivProved`・`Data.Array.index` の `primArrayIndexProved`) が検査なしに実行される。`--contracts=verify` でも
診断なしに通り、`check` でも実行時の検査が入らない:

```text
$ cirka run Main.cirka                     # 下の 1 つ目 (`g [0]`)
135780089462800                            (0 での除算の結果。未定義の動作)
$ cirka run --contracts=check Main.cirka   # 同じ
124494928674832
```

関数の型の仮引数・結果の洗練から解いたメタ変数も同じ: `choose pos ys` (`pos : Int -> {r : Int | r > 0}`) で `choose` の型の
変数が `{r : Int | r > 0}` になり、`ys : List Int` がそのまま `List {r : Int | r > 0}` として通る (2 つ目)。

FEAT-0306 は関数の型の仮引数・結果の洗練を推敲器で厳密に比べ (ADR-158)、関数の値を洗練の違う型で使う所に強制子を置く
(ADR-157。BUG-0074 の修正)。データ型の引数の中は緩いままで、その中の関数の型 (`List ({d : Int | d /= 0} -> Int)`) だけを
厳密に比べる。

## 再現手順

```cirka
module Main

f : List ({d : Int | d /= 0}) -> Int
f Nil = 0
f (d :: _) = divNZ 10 d

g : List Int -> Int
g xs = f xs

main : IO ()
main = printInt (g [0])
```

```cirka
module Main

pos : Int -> {r : Int | r > 0}
pos x = if x > 0 then x else 1

choose : (Int -> a) -> List a -> a
choose f Nil = f 0
choose f (y :: _) = y

use : List Int -> Int
use ys = divNZ 100 (choose pos ys)

main : IO ()
main = printInt (use [0])
```

```cirka
module Main

readPos : Int -> IO ({r : Int | r > 0})
readPos x = pure x

main : IO ()
main = do
  r <- readPos 0
  printInt (divNZ 100 r)
```

```sh
cirka run Main.cirka                     # どれも診断なしに通り、0 で除算する (Z3 があっても同じ)
cirka run --contracts=check Main.cirka   # 実行時の検査も入らない
```

## 期待される動作

データ型の引数の洗練を変位で比べる: 共変の位置で洗練を忘れる (`List {d : Int | d /= 0}` を `List Int` として使う) のはよく、
洗練を加える (`List Int` を `List {d : Int | d /= 0}` として使う) のは E1200 にして、要素ごとの検査 (`filter`・`map`) を
案内する (要素ごとの義務はデータの中身についての量化が要るので作らない)。反変・不変の位置 (関数の型の仮引数・可変の参照) は
厳密に比べる。関数の型の結果の洗練から解いたメタ変数も同じ規則に従う。

## 原因

`{x : A | p}` は `A` に簡約される型 `subsetOf A p` (spec-v0.0.4.md §3) なので、単一化 (`cirkalang-elab` の `Ev::unify`) は
whnf で `subsetOf` を展開して `List {d : Int | d /= 0}` と `List Int` を等しいとする。印 `primRefine` は値を部分集合型に
照合した所 (`check_refined`) にだけ付き、データ型の引数の型の違いは義務にならない。FEAT-0306 の厳密な比較
(`Ev::strict_refinements`) は関数の型の仮引数と結果だけに効く。

## 修正

- [x] 回帰テストを追加 (上の 3 つ。`verify` と `check`)
- [x] 修正

推敲器の厳密な比較 (`Ev::strict_refinements`。`primCoerce` のある Prelude で推敲するときだけ) で、データ型と primitive の
型の構成子の引数の中の洗練を、その引数の変位で比べる (12-cirkalang.md §9.1 の未決事項 27)。下の F2 と、ラムダの注釈の
向きも、厳密な比較のときだけ変える。`primCoerce` のない Prelude (単体テストの一部) では前のまま。検査器・Lint・lowering の
評価器は前と同じく緩く比べる (下の「緩く比べるもの」)。

### 規則

- 共変の引数 (値を取り出すだけ): 洗練を忘れてよい (`List {d : Int | d /= 0}` を `List Int` として使う)。加えるのは E1200
  (`List Int` を `List {d : Int | d /= 0}` として使う)。要素ごとの義務は作らない (データの中身についての量化が要る)。
  ただし相手がメタ変数なら、メタ変数が洗練型をそのまま取る (`choose pos ys` の `a`)。
- 反変の引数 (値を渡すだけ。関数の型の仮引数): 逆向き。加えてよく、忘れるのは E1200。
- 不変の引数: 洗練は同じでなければならない (`Ev::unify_part`)。
- 両側の洗練: 基の型を同じ向きで比べ、述語は同じでなければならない (含意は示さない)。
- メタ変数を頭に持つ型と型の構成子の適用 (`?m ?a` と `IO {r : Int | r > 0}`): パターン単一化で解けなければ一階の近似で
  頭を解き (`?m := IO`)、最後の引数を変位で比べる (`Ev::sub_flex`)。`pure (pos 3)` は `IO Int` として使える。
- 型の別名は、展開すると型の構成子・関数の型になるときに展開して比べる (`MyList {d}` は `List {d}`)。展開すると型の
  構成子の適用になる別名とメタ変数を頭に持つ型の適用 (`myIO (List Int)` (`myIO a = IO a`) と `?m (List nz)`) も、型の
  構成子と同じく `Ev::sub_flex` で比べる (レビューの指摘。前は対称な単一化に回って `?m := myIO` と解かれ、`pure nzs` が
  `IO (List Int)` では通るのに `myIO (List Int)` では E1253 (no instance for `Monad myIO`) になった。24ce7d2 でも同じ)。型の関数をメタ変数に適用したもの (`F ?a`) と、メタ変数で止まった
  計算 (`case` を持つもの) は展開せず、単一化が引数から解く。
- 対称な単一化 (`Ev::unify`) も、データ型の引数・中立項 (`IO`・型の変数の適用) の引数・一階の近似の最後の引数・ラムダの
  本体・構成子の引数 (添字の中の値が型を持つもの。`data Proxy (a : Type) = MkProxy` の `MkProxy {nz}`) の洗練を厳密に
  比べる (`unify_part`)。前は `subsetOf` を whnf で展開して同じとしていた。
- 束縛子に注釈を書いたラムダ (`check_lam`) は、注釈を期待される型、期待される仮引数の型を実際の型として比べる (呼び出す
  側が期待される型の値を渡すので)。前は逆向きで、データ型の引数の洗練を緩く比べていた間は違いが出なかった。期待される
  仮引数の型がまだ分からない (メタ変数) ときは、前と同じく注釈を解にする (`LType` の注釈を `Type` に解かないため)。仮引数の
  型は前と同じく期待される型。不一致は前と同じ向きで示す (`Elab::annotation_or_err`。expected はラムダを使う所の仮引数の
  型、found は注釈)。比べる向きだけを逆にし、示す向きまで逆にしていたのを、レビューの指摘で直した (`\(x : Bool) => 0` を
  `Int -> Int` として使うと expected `Bool`・found `Int` と出ていた)。データ型の引数の中の洗練の違いには、注釈についての
  注と help を付ける (下の「診断」)。
- 期待される型がデータ型・primitive の型の引数の中に洗練を持つ関数適用 (F2): 結果の型が明示的な引数に依らなければ、引数を
  照合する前に結果の型を期待される型と単一化する (失敗は無視する。構成子だけにしていたものを広げた)。`readPos x = pure x`
  は `x` に印が付く (`verify` では示せないので E0501、`check` では実行時の検査)。`if n >= 0 && n < 100 then pure (n + 1)
  else pure 1` は枝の条件の下で示せる。`map f xs` を洗練されたリストの所で使うと、`f` の結果が照合される。
  数えるのは共変・不変の所の洗練だけ (`Elab::refined_inside` が変位を合成して探す。`Pred (Pred nz)` の `nz` は共変の所)。
  反変の所の洗練 (`Pred {d : Int | d /= 0}`) は、洗練のない結果 (`Pred Int`) をそのまま使えるので先に単一化しない。前は
  数えていたので、`always n` (`always : a -> Pred a`) を `Pred {d…}` の所で使うと `a` が洗練型に解かれ、要らない印が `n` に
  付いた (`verify` は示せず E0501、`check` は実行時の検査。レビューの指摘)。不変の所の洗練は同じでなければならず、引数を
  照合するほかに通る道がないので数える。

実装: `crates/cirkalang-elab/src/eval.rs` の `Ev::sub` (厳密なときの腕)・`sub_args`・`sub_flex`・`sub_arg`・`sub_co`、
`unify_shallow`・`unify_spines`・`first_order` の `unify_part`。`elab.rs` の `check_lam`・`infer_app` (F2)。変位の計算と
E1200 の注は `elab/variance.rs`。

### 変位

データ型の変位は、構成子の後と、洗練されたフィールドを持つ構成子・トレイトの辞書の後に、全データ型の構成子の型から最小
不動点で求める (`elab/variance.rs` の `compute_variances`。結果は `Program::variances`、読むのは `Program::variance`)。
フィールドは共変、関数の型の仮引数は反転、結果はそのまま、型の構成子の引数はその変位と合成する。添字・型の変数の適用・
述語・メタ変数・分からないもの、データ型自身の型 (仮引数の型と添字の型) に出る仮引数は不変。使われない仮引数
(`data Ghost a = MkGhost`) も不変 (値について何も分からないので)。

primitive の型の表 (`Prim::variance`):

| 型 | 変位 | 理由 (prim の演算) |
|----|------|-------------------|
| `IO a`・`IO1 a` | 共変 | 動作の結果を取り出すだけ (`primPure`・`primBind`) |
| `RIO r a`・`Eff es a` | `a` は共変、`r`・`es` は不変 | 結果を取り出すだけ (`primRIO`・`primRunRIO`・`primEffWrap`・`primEffRun`)。領域と効果の並びは型の添字 |
| `Lazy a` | 共変 | `primDelay` が作り、`primForce` が取り出すだけ |
| `Thread a` | 共変 | `primJoin` が結果を取り出すだけ |
| `Array a` | 共変 | 共有された配列は読むだけ (`primArrayIndex`)。書き込み (`primArrayWrite`) は `Unique (Array a)` が要り、`primArrayThaw` は共有された配列を複製する |
| `Unique a` | 共変 | ほかに参照がないので、取り出した側だけが見る |
| `MVar`・`Chan`・`Cell`・`Ref`・`In`・`RefIn`・`Borrow`・`BorrowIO`・`UArray`・`Arena` など | 不変 | 書き込める (値が入りも出もする)、または添字 |

例: `List`・`Maybe`・`Pair` は共変、`data Pred a = MkPred (a -> Bool)` は反変、`data Endo a = MkEndo (a -> a)` は不変。

### 診断

E1200 に、洗練の違う所の型の構成子 (不変の中ならその不変の構成子) について注を付ける (`Elab::argument_difference` が
`Ev::sub` と同じ順で探す)。関数の型の仮引数・結果そのものの洗練の違いは、前からの注 (FEAT-0306) のまま。

legacy (`fail/refine/data_argument_refinements.stderr`):

```text
error[E1200]: type mismatch
  --> tests/cirkalang/fail/refine/data_argument_refinements.cirka:15:10
   |
15 | g xs = f xs
   |          ^^
   = note: expected `List {d : Int | d /= 0}`
   = note:    found `List Int`
   = note: a refinement inside the argument of `List` cannot be added without checking the elements
   = help: check the elements one by one: `map` over the list a function whose result has the refinement, or take the list apart with `case`
```

v2 (`fail/refine/data_argument_refinements_v2.stderr`):

```text
error[E1200]: type mismatch
  --> tests/cirkalang/fail/refine/data_argument_refinements_v2.cirka:13:32
   |
13 | fn g(xs : List Int) -> Int { f xs }
   |                                ^^
   = note: expected `List {d : Int | d /= 0}`
   = note:    found `List Int`
   = note: a refinement inside the argument of `List` cannot be added without checking the elements
   = help: check the elements one by one: `map` over the list a function whose result has the refinement, or take the list apart with `match`
```

ほかの注と help (両方の構文で同じ。違うのは `case` と `match` だけ):

- `IO` (`IO1`・`RIO`・`Eff` も): 「a refinement inside the argument of `IO` cannot be added without checking the result」、
  help「check the result: bind it, `x <- m`, and give it back with `pure x`, which checks it against the refinement」。
- ほかの primitive の型 (`Array` は「the elements」、`Lazy`・`Thread` は「the result」): help「check the values where the
  `Array` is made, against the refined type」。
- ほかのデータ型: 「…cannot be added without checking the values inside」、help「check the values inside: take the value
  apart with `case` (v2 は `match`) and build it again from values checked against the refinement」。
- 反変の所で忘れたもの: 「`Pred` takes in values of its argument (it is contravariant there): a refinement inside the
  argument cannot be forgotten」。
- 不変の所: 「`Endo` is invariant in its argument (values of it may go both in and out): the refinements inside the
  argument must be the same」。
- 述語の違うもの: 「the refinements inside the argument of `List` must have the same predicate (one that implies the other
  is not taken for it)」。
- 洗練が、値を照合する前に型の変数を解いた洗練型から来たもの (`append nzs ints` の `ints`。`ArgumentDifference::solved`):
  加える注のあとに、注「the refined type there is what a type variable was solved to before this value was checked: by an
  earlier value, or by the type that the result is used at」と help「if the refinement is not wanted there, give the
  refined value a type without it, `(e : T)`, or give first the value without it」を足す (レビューの指摘: `map` を案内する
  help だけでは、洗練のない `List Int` が欲しい利用者を誤らせる)。照合する時に期待される側がまだメタ変数であるものだけが
  対象で、`if`・`case` の分岐 (解を代入した型に照合する) には付かない。`choose pos ys` (`data_argument_refinements`) にも
  付く。
- ラムダの注釈 (`\(xs : List nz) => …` を `List Int -> Int` として使う): expected `List Int`・found `List nz`、注「the
  annotation adds a refinement inside the argument of `List`, which the values given to the lambda are not checked
  against」、help「annotate the parameter with `List Int`, the type that it has where the lambda is used」。反変・不変・述語の
  違いは上と同じ注に、この help を付ける。

### テスト

- `tests/cirkalang/fail/refine/data_argument_refinements.cirka`・`_v2.cirka` (`.stderr`): 上の 3 つの再現のうち `g`・
  `use` (`choose pos ys`)・`asPos` (`IO Int` を `IO {r…}` として返す)、反変 (`anyInt`)、不変 (`addTo`・`forget`)、入れ子
  (`firsts : Maybe (List Int)` を `Maybe (List {d…})` として返す)。E1200 が 7 つ。Z3 は要らない。
- `fail/refine/lambda_annotations.cirka`・`_v2` (`.stderr`、レビューの修正): ラムダの注釈の不一致を、ラムダを使う所の
  仮引数の型を expected として示す (`\(x : Bool) => 0` を `Int -> Int` として、`\(xs : List {d…}) => …` を
  `List Int -> Int` として使う)。E1200 が 2 つ。
- `fail/refine/type_variable_order.cirka`・`_v2` (`.stderr`、レビューの修正): 型の変数を先に解いた洗練 (`append nzs ints`・
  `if c then ints else nzs`)。E1200 が 2 つ。型の変数についての注と help は `append` の方だけに付く。
- `fail/refine/data_argument_marks.cirka`・`_v2` (`.stderr`): `pure 0`・`choose pos [0]`・`map (\_ => 0) [1, 2]` に付いた印が
  評価で偽になる (E0501 が 3 つ)。
- `run/v010/data_argument_forgetting.cirka`・`_v2` (`.stdout`): `List`・`Maybe`・`IO` の共変の忘却、反変の `Pred` で洗練を
  加える、`choose pos [1, 2]`、反変の所の洗練では結果を先に解かない (`anyNZ n = always n`。`n` に印が付かない)、
  `append ints nzs`、`IO` の別名 (`myIO a = IO a`) の所で使う `pure nzs`。警告も Z3 の要る義務もない。
- `verify/fail/data_argument_results.cirka`・`_v2` (`.stderr`): 3 つ目の再現。`readPos x = pure x` の `x` が義務になり、
  反例 `x = 0` で E0501。
- `verify/pass/data_argument_results.cirka`・`_v2` (`.stdout`): `pure (n + 1)` を枝の条件の下で示し、`map` の関数の結果を
  洗練されたリストの要素として示す (F2)。
- `tests/cirkalang.rs` の `cirkalang_data_argument_refinements_in_every_mode`: `data_argument_refinements` は
  `--contracts=check` と `off` で同じ E1200。`data_argument_marks` は `check` で同じ E0501、`off` では通る。
  `verify/fail/data_argument_results` (3 つ目の再現) は `check` で W0507 になり、実行すると `readPos` の検査で止まる
  (0 で除算しない)。
- 費用ゼロ: `contracts/refined_values`・`requires_v2`・`proved` (と洗練のない版) に、共変の忘却 (`List nz` を `List Int`、
  `IO nz` を `IO Int` として使う) と `pure` に渡す値の照合を加えた。レビューの修正で `refined_values` に反変の所の洗練
  (`anyNZ n = always n` を `Pred nz` として使う。F2 が `n` に印を付けない) を加えた。`cirkalang_refined_values_cost_nothing`・
  `cirkalang_preconditions_cost_nothing` は洗練のない版と MIR・LLVM IR が同じこと、`cirkalang_proofs_remove_checks` は
  証明済みの除算に実行時の検査がないことを確かめる。
- 単体テスト: `cirkalang-elab` の `variances_of_data_types` (変位の表)・`variances_of_primitive_types` (primitive の表の
  すべての項目)・`data_arguments_compare_by_variance` (受け入れと拒否と注。ラムダの注釈の向きを含む)・
  `constructor_arguments_compare_refinements_exactly` (構成子の引数)・
  `results_are_unified_first_where_refinements_are_taken_out` (F2 は共変・不変の所の洗練だけ)・
  `annotations_are_shown_the_usual_way_round`・`the_first_value_decides_a_type_variable`・
  `aliases_of_type_formers_take_applied_metas`、`cirkalang-check` の `refinements_inside_data_arguments_are_obligations`。
- Phase 1-4 で足した legacy のテストには `-- syntax: legacy` を付けた。`tests/cirkalang.rs` の名前付きのテストは、名前の
  `_v2` ではなく見出しの `-- syntax:` から構文を選ぶ (`syntax_flag`。既定の構文を v2 にしても読み方が変わらない)。

既存の期待出力は一つも変わらなかった (`lib/`・`tests/`・`bench/` に、データ型の引数に洗練を加える使い方はなかった)。

### コンパイル時間

この修正と BUG-0082 の修正 (FEAT-0307 Phase 1-4 Unit S1 とそのレビューの修正) の前 (24ce7d2) と後で、core・std・linalg の
すべてのモジュールを import するプログラムの `cirka check --syntax=legacy` を、Docker で dev ビルド (opt-level 1) の
`cirka` を交互に 5 回ずつ実行して測った (FEAT-0306 と同じ方法。レビューの指摘):

- 最小: 前 1.353 s、後 1.261 s。中央値: 前 1.384 s、後 1.400 s (+1.2%)。
- 後の 4 回目 (1.935 s) は外れ値で、ほかの 4 回は 1.261〜1.428 s (前の 5 回は 1.353〜1.434 s)。

差は測定のばらつきの中にあり、別名の展開 (`Ev::refinement` の `unalias`)・変位での比較・`refined_inside`・
`endless_refinements` の時間は、この大きさのプログラムでは見えない。

### 限界

- 洗練を加えられるのは、値を一つずつ照合する所 (リテラルの要素、`pure` に渡す値、`map` の関数の結果、構成子のフィールド)
  だけ。`filter` は結果の型が `List a` なので洗練を加えられない (help でも案内しない)。
- 述語の含意は示さない: `List {d : Int | d > 0}` は `List {d : Int | d /= 0}` として使えない (E1200)。
- 型の別名を通して使うデータ型の仮引数 (別名の本体は変位の計算の後に推敲される) は不変になる。
- F2 で結果の型の単一化に失敗しても無視する (前の構成子の場合と同じ)。その後の引数の照合と `sub` が同じ違いを E1200 にする。
- F2 は、期待される型に共変・不変の所の洗練があると、反変の所の洗練も含めて全体を先に単一化する (`Pair (Pred nz) (List
  nz)` のような型)。反変の所に要らない印が付きうる (健全だが、示せない義務になりうる)。
- 型の変数は、最初に照合した値の型 (洗練型ならそのまま) に解かれる。後の値はその型に照合するので、結果が順に依る:
  `append nzs ints` (`nzs : List nz`・`ints : List Int`) は E1200、`append ints nzs` は `List Int` として通る。`if` の
  分岐は `Bool` の構成子の順 (`else` が先) に照合されるので、`if c then ints else nzs` が E1200、`if c then nzs else ints`
  が通る (分岐の E1200 には型の変数についての注が付かない)。回避: 洗練のない値を先に渡す、洗練された値に洗練のない型を
  書く (`(nzs : List Int)`)。E1200 には上の注と help を付ける。直すには型の変数の下限を集めて後で解く仕組み (部分型の
  制約) が要る。
- 構成子の値の引数は、型の仮引数 (`Cons {a}` の `a`) も含めて厳密に比べる。`forget : List nz -> List Int` について
  `Refl : forget [1] = [1]` は E1200 (左は `Cons {nz} 1 (Nil {nz})`、右は `Cons {Int} 1 (Nil {Int})`)。前は `subsetOf` を
  展開して同じとしていた。値の型の仮引数は値の同一性に関わらないので緩めても健全と思われるが、添字の中で型を持つ値
  (`MkProxy {nz}`) の仮引数と区別して確かめていないので、厳密なままにした。
- 反変の所の入れ子 (`Pred (List {d…})` を `Pred (List Int)` として使う) の注は、向きを反転した後の `List` について
  「cannot be added」と言う。
- v2 のファイルでも、注の中の型は `{d : Int | d /= 0}` と表示される (型の表示は構文によらない。前から同じ)。

### 緩く比べるもの

Lint (`cirkalang-elab` の `lint.rs`)・lowering・検査器 (`cirkalang-check`) の評価器は `strict_refinements` を持たず、
データ型の引数の洗練を前と同じく `subsetOf` を展開して比べる。これは健全: それらが見るのは推敲済みのプログラムで、
`subsetOf a p` は実行時に `a` と同じ表現を持つ (印は消去される)。洗練の義務は推敲器が置いた印 (`primRefine`) と強制子だけ
から生まれ、推敲器が上の規則で洗練の加わる所を E1200 にするか印にするので、検査器が仮定する洗練 (束縛・フィールド・結果) は
どこかで示されたか、実行時に検査されたものだけになる。Lint の型の比較は型の構造の検査で、洗練の義務ではない。

この前提は、ほかの 2 つの穴 (どちらもこの修正の前からあり、変位の比較とは別の仕組み) が FEAT-0307 Phase 1-4 の Unit S2
で直るまで成り立たなかった: トレイトで多相な関数の型の変数が洗練型に解かれ、その結果が洗練されたものとして仮定される
BUG-0081 (`sum ys` の結果が `d /= 0` を満たすとされる。制約の型のメタ変数を基の型だけにして直した) と、インスタンスの
解決が実装の頭と制約の引数の洗練を whnf で落として照合する BUG-0114 (`impl Consume {d : Int | d /= 0}` が `Consume Int`
の目標に答える。インスタンスを選ぶ型の洗練を E1263 にして直した)。

## メモ

- FEAT-0306 の調査 (BUG-0074 の設計) で見つけた。FEAT-0306 では BUG-0074 (関数の値) だけを直し、これは直さない。
- `lib/`・`tests/`・`bench/` のプログラムに、データ型の引数に洗練を加える使い方 (`List Int` を `List {d : Int | d /= 0}` と
  して使う) はなかった。変位で比べても、コーパスの期待出力は変わらなかった。
- FEAT-0307 Phase 1-4 Unit S1 のレビュー (独立した 2 本) の指摘を直した: F2 が反変の所の洗練でも結果を先に解いていた、ラムダの
  注釈の不一致の expected と found が逆に出ていた、`IO` の別名とメタ変数を頭に持つ型の適用を変位で比べていなかった、型の変数を
  先に解いた洗練に誤った help が付いていた、primitive の型の変位の表を確かめるテストがなかった (上の「修正」と「テスト」)。
  型の変数の解が引数の順に依ること (限界) は、後の docs pass で仕様の既知の制限にも載せる。
