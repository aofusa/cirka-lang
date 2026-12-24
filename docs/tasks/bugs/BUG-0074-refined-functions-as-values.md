# BUG-0074: 洗練された仮引数を持つ関数を洗練のない関数の値として使うと、証明義務が生まれない

- 状態: done
- 重大度: critical
- 発見箇所: FEAT-0305 (v2 の `requires` を関数全体の事前条件にする調査)
- 関連: FEAT-0305, FEAT-0306, FEAT-0232, FEAT-0233, FEAT-0234, BUG-0080, BUG-0081

## 現象

仮引数が部分集合型の関数 (Prelude の `divNZ`・`Data.Array` の `index`、利用者の `{d : Int | d /= 0} ->`・v2 の
`refined(d : Int | d /= 0)`・legacy の `requires`) を、洗練のない仮引数の関数の値として渡すと (`map (divNZ 10) xs` で
`xs : List Int`)、渡される値についての義務がどこにも生まれない。`--contracts=verify` でも診断なしに通り、`check` でも
実行時の検査が入らない。証明済みとして検査を除いた演算 (`primDivProved`・`primArrayIndexProved`) が検査なしに実行され、
0 での除算で止まり、配列の範囲外を読む (メモリ安全の違反):

```text
$ cirka run Main.cirka        # map (divNZ 10) xs、xs = [1, 0]
(SIGFPE で終了。終了コード 136)
$ cirka run Main.cirka        # map (A.index arr) is、is = [0, 100000000]
segmentation fault            (終了コード 139)
```

利用者の関数では、直接の呼び出し (`safeDiv 10 d`) は W0507 の検査で止まるのに、同じ関数を `map` に渡すと検査されない:

```text
$ cirka run --contracts=check Main.cirka
21
requireshole: contract violated in `Main.divOne`: d /= 0
```

(1 行目の `21` は `map (safeDiv 10) [1, 0]` の和。`0` を検査なしに渡している。)

リストのリテラルを直接渡すとき (`map (A.index arr) [0, 1000000]`) は、`map` の型の変数が部分集合型に解けて要素ごとに義務が
生まれる (E0501)。穴になるのは、値の型が洗練のない型として先に決まっているとき (仮引数・`let` の値・関数の結果) である。

v2 の `requires` (FEAT-0305、12-cirkalang.md §9.1 の設計判断 25) は消去される暗黙の仮引数なので、名を挙げる仮引数を渡さない
関数の値は型エラーになり、この穴はない (`map (clamp lo hi) xs` は部分適用で義務を持つ。事前条件の違う関数の値も、単一化が
述語を比べるので別の型)。

## 再現手順

```cirka
module Main

divAll : List Int -> List Int
divAll xs = map (divNZ 10) xs

main : IO ()
main = printInt (sum (divAll [1, 0]))
```

```cirka
module Main

import Data.Array as A

getAll : A.Array Int -> List Int -> List Int
getAll arr is = map (A.index arr) is

main : IO ()
main = printInt (sum (getAll (A.fromList [1, 2, 3]) [0, 100000000]))
```

```cirka
module Main

safeDiv : (n : Int) -> (d : Int) -> Int
  requires d /= 0
safeDiv n d = n + d

divAll : List Int -> List Int
divAll ds = map (safeDiv 10) ds

divOne : Int -> Int
divOne d = safeDiv 10 d

main : IO ()
main = do
  printInt (sum (divAll [1, 0]))
  printInt (divOne 0)
```

```sh
cirka run Main.cirka                     # 1 つ目と 2 つ目 (Z3 がなくても診断なしに通る)
cirka run --contracts=check Main.cirka   # 3 つ目
```

v2 (`cirka run --syntax=v2 --contracts=check`) も同じ:

```cirka
fn safeDiv(n : Int, refined(d : Int | d /= 0)) -> Int { n + d }

fn divAll(ds : List Int) -> List Int { map (safeDiv 10) ds }

fn divOne(d : Int) -> Int { safeDiv 10 d }

fn main() -> IO () { do { printInt (sum (divAll [1, 0])); printInt (divOne 0) } }
```

## 期待される動作

洗練された仮引数の関数を洗練のない仮引数の関数として使う所に義務を作る: `f : {x : A | p} -> B` を `A -> B` として使うなら、
任意の `x : A` について `p x` を示す (`map (divNZ 10) xs` は `verify` で E0501、`check` で関数を
`\x => f (checkContract p msg x)` にする)。示せない使い方は、値の型を洗練する (`List {d : Int | d /= 0}`) か、ラムダで
条件を書いて直す。

## 原因

`{x : A | p}` は `A` に簡約される型 `subsetOf A p` (spec-v0.0.4.md §3) なので、単一化は whnf で `subsetOf` を展開して
`{d : Int | d /= 0} -> Int` と `Int -> Int` を等しいとする。印 `primRefine` は値を部分集合型に照合した所 (`check_refined`)
にだけ付くので、関数の値の仮引数の型の違いは義務にならない。

## 修正

- [x] 回帰テストを追加 (上の 3 つと v2。`verify` と `check`)
- [x] 修正 (FEAT-0306 の項目 1、ADR-157・158、12-cirkalang.md §9.1 の設計判断 27)

推敲器 (`cirkalang-elab` の `elab/coerce.rs`) は、関数の値を仮引数・結果の洗練の違う関数の型の所 (引数・定義の本体・注釈・
`let` の型と、束縛子に洗練を書いたラムダ) で使うと、強制子 `primCoerce {A} {B} w f` (Prelude の非公開の prim。実行時は `f`)
を置く。消去される `w` は `f` を η 展開したラッパーで、値の仮引数が求める洗練と、期待する型が結果に求める洗練の印
`primRefine` を持つ。洗練の一致は定義の終わりに決め、一致すれば何も置かない (関数の型の仮引数の位置で洗練だけが解く
メタ変数は、ほかの制約を待って、残れば洗練された型を既定にする)。推敲器の単一化は関数の型の仮引数・結果の洗練を厳密に
比べる (`Ev::strict_refinements`)。`cirkalang-check` はラッパーの印を値の使用の義務にし、`check` は示せなかった強制子を
`let coerced$ = f in …` にして実行時に検査する。lowering は強制子と印を呼び出しなしに値にする (-O0 でも)。型が後で洗練型と
分かるリテラル (`g (id [0])`) も印を持つようにした。

- 回帰テスト: `tests/cirkalang/verify/fail/refined_values.cirka` (上の legacy の 3 つと、`pick (divNZ 10) xs`・洗練を書いた
  ラムダ・`let k : Int -> Int = divNZ 10`・結果を洗練した `pos = neg`。それぞれ E0501)・`refined_values_v2.cirka` (v2 の
  `refined(…)` の `map (safeDiv 10) ds`・ラムダ・`let`)、`check` の `cirkalang_refined_values_checked_at_run_time`
  (`contracts/refined_values_check{,_v2}.cirka`。インタプリタとネイティブで、違反は終了コード 1 と「contract violated in
  `Main.divAll`: parameter `d` of `Prelude.divNZ`: d /= 0」など)、一致・示せる使用の `verify/pass/refined_values.cirka`・
  `run/v010/refined_function_values.cirka`、リストの中の関数の E1200 の `fail/refine/refined_function_in_data.cirka`、
  リテラルの `fail/refine/literal_later_refined.cirka`、費用 0 の `cirkalang_refined_values_cost_nothing` (`off`・`verify`・
  `check` で洗練のない同じプログラムと -O0・-O2 の MIR・LLVM IR が同一)、推敲器と検査器の単体テスト。

レビュー (FEAT-0306 の項目 1) で見つかった穴と誤りを直した:

- 計画をラッパーの束縛子 (`coerced$`・仮引数・結果の `let r`) の深さで作る (946b1a6)。前の仮引数を名で挙げる洗練
  (`Data.Array.index` の添字、legacy の `requires`、仮引数についての結果の洗練) が別の変数を指し、`verify` で誤った義務を
  示し (健全でない)、TT Lint の内部エラーにもなっていた。テスト: `verify/fail/refined_values_dependent.cirka`、
  `contracts/refined_values_check_dependent.cirka`、単体テスト `coercion_wrappers_refer_to_their_own_binders`。
- ラッパーを仮の項のある所で、その所の型から作る (de3871c)。評価が浅い所に写した仮の項で内部エラー「coercion N unknown
  here」になっていた (`runAt ((\x => MkAt inc x) n)`。項目 1 の前は動いた)。テスト: `run/v010/coercion_copies.cirka`、単体テスト
  `copied_coercions_get_their_own_wrappers`。
- 洗練された既定を待つ型の変数に照合した、型の分からない値 (遅れた値) を基の型で照合し、洗練を印にする (7b1cd19)。値の型が
  型の変数を洗練型に解き、`-`・`fromInt`・`sum` の結果が洗練されたものとして信じられて (BUG-0081 の仕組み)、
  `map (divNZ 10) [5 - 5]`・`map (A.index arr) [1 - 2]` が `check` でも検査なしに通っていた (項目 1 の前は E0501)。既定を与える時に
  トレイトの制約を持つ型の変数には基の型を既定にし、パターンの照合が要る型の変数にも既定を与える。テスト:
  `fail/refine/late_values{,_v2}.cirka`、`verify/fail/late_values.cirka`、`contracts/late_values_check.cirka`、
  `run/v010/refined_default_pattern.cirka`、単体テスト `late_values_are_checked_at_the_base_type`。
- 束縛子の注釈が期待する型の洗練を忘れるだけのラムダを、強制子なしに期待する型で受け付ける (e24bc86。誤った E1200 だった)。
  E1200 の案内を、型の変数の所 (`IO (Int -> Int)` の所の `pure (divNZ 10)`) でも正しい言い方にした。テスト:
  `run/v010/lambda_param_refinements.cirka`、`fail/refine/refined_function_in_data.cirka`。
- 片側だけ型の別名で書いた洗練を、厳密な単一化で別名を展開して同じ型としない (69f1cc8)。別名で書いた洗練は値の照合で
  見えないので (BUG-0082)、`List (nz -> Int)` の所に `List ({d : Int | d /= 0} -> Int)` の値を渡すと、`check` でも検査なしに
  0 で割った。E1200 に別名の注と案内を付ける。テスト: `fail/refine/refined_function_alias.cirka`。
- 診断と実行時の検査の経路のテストを足した (6e39c8a): 値の型の仮引数の型の中の洗練 (`nested = app0`)・変数の関数の値
  (`useF f xs = map f xs`) の E0501、結果とラムダの強制子の実行時の検査 (`contracts/refined_values_check_results.cirka`)、
  消去される変数を使う強制子の E0501 (`contracts/refine_erased.cirka`)。

## メモ

- FEAT-0305 の調査で、v2 の `requires` を最後の仮引数の洗練から関数全体の事前条件に変えた理由の一つ (ADR-156)。v2 の
  `requires` の関数を名を挙げる仮引数なしに関数の値にすると E1200 で、ラムダに書くよう案内する
  (`fail/refine/precondition_partial_v2.cirka`)。
- 直さなかったもの (FEAT-0306): データ型と `IO` の引数の中の洗練は緩く比べたまま (`List Int` を `List {d : Int | d /= 0}` と
  して渡せる。BUG-0080)。トレイトで多相な関数の洗練型での具体化 (`sum ys` の結果が洗練されたものとして扱われる。BUG-0081)。
  関数の型の仮引数の結果の洗練 (`g : Int -> {r : Int | r > 0}`) は、その適用 `g x` の結果について仮定しない (保守的な E0501。
  12-cirkalang.md §9.1 の未決事項 29。チケットにはしない)。v2 の `requires` (事前条件) は強制子の対象外で、事前条件の違う関数は
  別の型のまま。型の別名で書いた洗練型が見えないこと (BUG-0082、未決事項 31)。関数の値の洗練だけが解く型の変数にトレイトの
  制約がかかると基の型を既定にするので、`both (divNZ 10) (\d => d * 2) 5` は E0501 になる (未決事項 30)。
