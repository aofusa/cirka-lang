# BUG-0080: データ型と `IO` の引数の中の洗練型が比べられず、洗練のない値が洗練された値として通る

- 状態: todo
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

- [ ] 回帰テストを追加 (上の 3 つ。`verify` と `check`)
- [ ] 修正

案: データ型の宣言から引数の変位を求め (構築子のフィールドでの出現。`IO` などの primitive の型は共変と宣言する)、推敲器の
単一化で共変の引数に洗練を加えるのを E1200 にする。legacy のプログラムの診断が変わるので Phase 1-4 (`spec-v0.1.0.md`、
12-cirkalang.md §9.1 の未決事項 27)。

## メモ

- FEAT-0306 の調査 (BUG-0074 の設計) で見つけた。FEAT-0306 では BUG-0074 (関数の値) だけを直し、これは直さない。
- `lib/`・`tests/`・`bench/` のプログラムがデータ型の引数に洗練を加える使い方 (`List Int` を `List {d : Int | d /= 0}` として
  使う) をしているかは調べていない。変位で比べるときに、コーパスの診断が変わらないかを確かめる。
