# BUG-0115: 引数より先に推敲するラムダの仮引数が基の型になり、洗練を保つ関数の本体を示せない

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0307 Phase 1-4 Unit S2 (BUG-0081 の回帰テスト `run/v010/trait_refined_values` を書いたとき)
- 関連: BUG-0081, BUG-0080, FEAT-0306, FEAT-0307

## 現象

洗練された要素のリストを、注釈のないラムダを先に取る多相な関数に渡し、結果を洗練型として使うと、ラムダの仮引数の型が
基の型 (`Int`) に決まり、本体の洗練を示せない (`verify` で E0501。`--contracts=check` では示せない義務として実行時の
検査になる)。下の再現手順の `b1.cirka`:

```text
error[E0501]: cannot prove the refinement `x /= 0`
 --> b1.cirka:8:22
  |
8 | keep xs = map (\x => x) xs
  |                      ^ in `Main.keep`
  = note: counterexample: x = 0
  = help: check the value, add a condition (`if`), or refine the type of what it is computed from
```

v2 の `c1.cirka` も同じ E0501 (`c1.cirka:6:47`、`map (\x => x) xs` の `x`)。トレイトの制約は関わらない (`map : (a -> b) ->
List a -> List b`)。束縛子に注釈したもの (`map (\(x : nz) => x) xs`) と、リストを先に渡すもの (`mapR xs (\x => x)`、
`mapR ys f = map f ys`) は通る。

## 再現手順

`b1.cirka`:

```cirka
-- syntax: legacy
module Main

nz : Type
nz = {d : Int | d /= 0}

keep : List nz -> List nz
keep xs = map (\x => x) xs

main : IO ()
main = printInt (sum (keep [1, 2]))
```

`c1.cirka`:

```cirka
-- syntax: v2
module Main;

fn nz() -> Type { refined(d : Int | d /= 0) }

fn keep(xs : List nz) -> List nz { map (\x => x) xs }

fn main() -> IO () { printInt (sum (keep [1, 2])) }
```

```sh
cirka check --syntax=legacy b1.cirka   # E0501
cirka check --syntax=v2 c1.cirka       # E0501
```

FEAT-0307 Phase 1-4 Unit S2 の変更の前のコミット (`feat/cl-v010-syntax` の 710a402) で、Docker の中で確かめた。

## 期待される動作

型の誤りなく通る (`a` も `b` も `nz` で、`\x => x` は `nz -> nz`)。

## 原因

推定: 引数は左から推敲する。期待する型 `List nz` から結果の型の変数 `b` が先に `nz` に決まり (結果を期待する型と先に
単一化する。BUG-0080)、ラムダは `?a -> nz` に対して検査される。本体の `x` (型 `?a`) を `nz` に対して検査すると、一階の位置の
規則で洗練は印 (義務) になり、`?a` は基の型 `Int` に解ける。後の `xs : List nz` は `List Int` として通る (共変の忘却) が、
印の義務は `x : Int` について示せない。

## 修正

- [ ] 回帰テストを追加 (legacy と v2。束縛子に注釈したものと、引数の順を入れ替えたものも)
- [ ] 修正

案: 型がまだ解けていないメタ変数である値を洗練型に対して検査するときは、メタ変数を洗練型で解いて印を付けない
(`unify_refined` の「メタ変数は洗練型をそのまま取る」と同じ)。または、仮引数の型の分からないラムダの推敲を他の引数の後に
延ばす。

## メモ

- Unit S2 (BUG-0081) の変更の前からある (上の確認)。制約のない関数なので、S2 の基の型だけのメタ変数も使われない。
  `run/v010/trait_refined_values` の `keep` は再帰で書いて避けた。
