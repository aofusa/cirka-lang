# BUG-0073: `trait` のメソッドと `effect` の操作の契約・部分集合型が内部エラーか誤った診断になる

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0305 (v2 の `requires` を関数全体の事前条件にする調査)
- 関連: FEAT-0305, FEAT-0233, FEAT-0210, FEAT-0261

## 現象

`trait` のメソッドのシグネチャに部分集合型・契約を書くと、両方の構文で内部エラーか分かりにくい診断になる (以前から):

- 部分集合型の仮引数・結果 (legacy の `{k : Int | k > 0} ->`、v2 の `refined(k : Int | k > 0)`) と legacy の `requires`
  (最後の仮引数の洗練): TT Lint の内部エラー。メソッドの選択子・既定の実装・使う所ごとに出る。

  ```text
  internal compiler error: TT Lint: in `Main.sz`: error term in an elaborated program
    = note: this is a bug in the compiler; please report it with the input program
  internal compiler error: TT Lint: in `Main.useSz`: error term in an elaborated program
  ```

- `ensures` (両方の構文): 述語が `Bool` にならない E1200。型の表示が内部の形。

  ```text
  error[E1200]: type mismatch
   --> Main.cirka:2:41
    |
  2 |   fn sz(x : a, k : Int) -> Int ensures (r => r > 0);
    |                                         ^^^^^^^^^^
    = note: expected `Bool`
    = note:    found `_ a x k result$ result$`
  ```

`effect` の操作では、legacy の `requires` が仮引数を参照しなくても E1121 になり、原因を指さない (`>` は Prelude の名前):

```text
error[E1121]: `>` is used before its signature
 --> Main.cirka:7:16
  |
7 |     requires 1 > 2
  |                ^ a type can only use what is declared before it
  = help: move the definition before the signature that uses it
```

(部分集合型の仮引数と、仮引数を参照する `requires` は「the arguments of an operation are plain values」の E1122 で、正しい。)

v2 の `requires` は FEAT-0305 (12-cirkalang.md §9.1 の設計判断 25) で関数全体の事前条件になり、`trait` のメソッドと `effect` の
操作に書くと E1008 になった (「a method of a `trait` has no precondition」・「an operation of an `effect` has no
precondition」)。v2 の `refined(…)` と `ensures` は従来どおりこの不具合に当たる。

## 再現手順

legacy (`requires`。`{k : Int | k > 0}` の仮引数も同じ内部エラー):

```cirka
module Main

trait Sized (a : Type) where
  sz : (x : a) -> (k : Int) -> Int
    requires k > 0

impl Sized Int where
  sz x k = x + k

useSz : Int -> Int
useSz k = sz 3 k

main : IO ()
main = printInt (useSz 1)
```

v2 (`cirka check --syntax=v2`。`fn sz(x : a) -> refined(r : Int | r > 0);` の結果も同じ内部エラー、
`fn sz(x : a, k : Int) -> Int ensures (r => r > 0);` は E1200):

```cirka
trait Sized(a : Type) {
  fn sz(x : a, refined(k : Int | k > 0)) -> Int;
}

impl Sized Int {
  fn sz(x, k) { x + k }
}

fn main() -> IO () { do { putStrLn (show (sz 3 1)) } }
```

legacy の `effect` の操作:

```cirka
module Main

import Std.Effect

effect Sink where
  emit : Int -> ()
    requires 1 > 2

main : IO ()
main = printInt 1
```

```sh
cirka check Main.cirka
```

## 期待される動作

`trait` のメソッドの部分集合型・`ensures` は、関数と同じく呼び出し側の義務と実装の仮定になる (実装 (`impl` のメソッド) は
仮引数の洗練を仮定し、結果の洗練を示す)。扱わないなら、内部エラーにせず位置付きの診断 (E1008 など) で拒否する。
`effect` の操作の `requires` は、v2 と同じく「操作は事前条件を持たない」診断にする。

## 原因

未調査。メソッドのシグネチャは辞書の構築子 `Name$Dict` のフィールドの型になる (`cirkalang-resolve` の `trait_`) ので、
部分集合型が構築子の型の推敲の経路を通り、関数のシグネチャと同じ扱い (`ensures` の述語の β 簡約、`primRefine` の印) を
受けないと思われる。`effect` の操作の E1121 は、操作の型を生成した宣言の位置で検査するためと思われる。

## 修正

- [ ] 回帰テストを追加 (`trait` のメソッドの部分集合型の仮引数・結果・`ensures`・legacy の `requires`、legacy の `effect` の
      操作の `requires`。両方の構文)
- [ ] 修正

## メモ

- v2 の `requires` の E1008 のテストは `cirkalang-syntax` の `requires_is_a_precondition_of_the_function` と
  `fail/syntax-v2/contracts.cirka`。
