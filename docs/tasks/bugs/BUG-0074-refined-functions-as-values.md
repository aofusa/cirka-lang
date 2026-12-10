# BUG-0074: 洗練された仮引数を持つ関数を洗練のない関数の値として使うと、証明義務が生まれない

- 状態: todo
- 重大度: critical
- 発見箇所: FEAT-0305 (v2 の `requires` を関数全体の事前条件にする調査)
- 関連: FEAT-0305, FEAT-0232, FEAT-0233, FEAT-0234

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

- [ ] 回帰テストを追加 (上の 3 つと v2。`verify` と `check`)
- [ ] 修正

案: 単一化で部分集合型を展開せず (同じ述語の部分集合型どうしだけ等しい)、関数の型の仮引数の位置で洗練が落ちるときは、
推敲器が関数の値を η 展開した `\x => f (primRefine p site x)` に置き換えて義務を作る (変換の印。結果の位置で洗練が加わる
ときも同じ)。展開は推論の途中の型 (メタ変数) では決まらないので、どこで行うかは設計が要る。

## メモ

- FEAT-0305 の調査で、v2 の `requires` を最後の仮引数の洗練から関数全体の事前条件に変えた理由の一つ (ADR-156)。v2 の
  `requires` の関数を名を挙げる仮引数なしに関数の値にすると E1200 で、ラムダに書くよう案内する
  (`fail/refine/precondition_partial_v2.cirka`)。
