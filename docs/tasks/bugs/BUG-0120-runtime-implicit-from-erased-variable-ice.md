# BUG-0120: 実行時に渡す暗黙引数を消去された変数から推論すると TT Lint の内部エラーになる

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0307 のレビュー (Phase 1-4 Unit D1、未決事項 19 の確定の後の `impl` の変数)
- 関連: FEAT-0307, FEAT-0305, BUG-0076

## 現象

実行時に渡す暗黙引数 (v2 の `[many k : Int]`、legacy の `{ω k : Int}`) を推論し、その値が消去された変数 (多重度 0) を
使うと、型検査を通り、TT Lint の内部エラーになる。関数の消去された暗黙引数 (v2 の `implicit`、legacy の自動の束縛) でも、
`impl` の消去された変数 (未決事項 19 の確定で `implicit` は 0。legacy では頭が束縛する変数) でも起きる。

```text
internal compiler error: TT Lint: in `Main.f`: erased variable `n` used at runtime
  = note: this is a bug in the compiler; please report it with the input program
```

`impl` のメソッドでは `in` の後がメソッド (`Main.impl$Sh$1$sh`) になる。暗黙引数がインスタンスのとき
(`Width (Tagged n Char)` のインスタンスが `n` を実行時に取る) は以前から E0304 になる (`try_solve`) が、インスタンスでない
暗黙引数は調べていなかった。

## 再現手順

```cirka
data Tagged (n : Int) (a : Type) = MkTagged a

trait Width a where
  width : a -> Int

impl {n : Int} -> Width (Tagged n a) where
  width _ = n

widthOf : {ω k : Int} -> Tagged k Char -> Int
widthOf t = width t

f : Tagged n Char -> Int
f t = widthOf t

main : IO ()
main = print (f (MkTagged 'x' : Tagged 3 Char))
```

```sh
cirka check --syntax=legacy Main.cirka
```

v2 では `fn widthOf[many k : Int](t : Tagged k Char) -> Int { width t }` を `fn f[implicit n : Int](t : Tagged n Char) -> Int
{ widthOf t }` や `impl[implicit n : Int] Sh (Tagged n Char) { fn sh(t) { widthOf t } }` から呼ぶ。

## 期待される動作

名前で消去された変数を実行時に使ったのと同じく E0304 にする。案内は束縛の仕方を書く (関数では `many` で束縛する、
`impl` の変数なら `impl` での宣言の仕方)。

## 原因

`cirkalang-elab` の `insert_implicits` は、多重度が 0 でない暗黙引数をメタ変数で補い、型として実行時に渡す可能性のある
ものだけを `check_type_arg_at_runtime` (BUG-0076) で調べていた。値の暗黙引数のメタ変数が消去された変数に解けても、
多重度の数え上げは補った所 (メタ変数) を見ないので E0304 にならず、Core に下ろす前の TT Lint が見つける。

## 修正

- [x] 回帰テストを追加
- [x] 修正

`insert_implicits` (`crates/cirkalang-elab/src/elab.rs`) は、実行時のコードで、多重度が 0 でない、インスタンスでない暗黙引数を
`runtime_implicits` に記録する (インスタンスは従来どおり `try_solve` が見つけた所で調べる)。定義のメタ変数を解き終えた所
(`solve_pending(true)`) で `check_runtime_implicits` (`elab/runtime_types.rs`) が、解けた値が消去された変数を実行時に使うかを、
下ろし方と TT Lint と同じ規則 (適用する関数の型が消去する引数、ラムダ・`let` の束縛の多重度) で調べ、補った所の E0304 に
する: 「erased variable `n` is used at runtime by the implicit argument `k` of `Main.widthOf`」、注記「`Main.widthOf` takes `k`
at run time, and here `k` is `n`」。案内はファイルの構文で書く (`bind_many_help`。インスタンスの E0304 の案内と共通にした):
v2 は「bind `n` with `many` (`many n : …`)」、legacy は「bind `n` with multiplicity ω (`{ω n : ...}` for an implicit
argument)」、`impl` の値の変数なら「declare it `many n : Int` in the `impl` to pass it at run time」(legacy は「declare it in
the `impl` to pass it at run time: `impl {n : Int} -> …`」)。値にメタ変数やエラーが残るものは調べない (別のエラーになる)。
値の `match` (型の中の `if`・`match` から推論した値、`W (if (b) { 1 } else { 2 }) Int`) は、分岐が 2 つ以上なら値で分岐を
選ぶので、`match` する値を実行時に使う (TT Lint と同じ規則。分岐が 1 つなら使わない)。

回帰テスト:

- `crates/cirkalang-elab/src/tests.rs`: `implicit_arguments_inferred_from_erased_variables` (関数と `impl` のメソッドの E0304、
  型の中の `if` (v2 と legacy)、通る場合: `many n` で束縛する、`implicit` の暗黙引数に渡す、`impl[many n : Int]`、変数を
  消去される所 (構築子の型の引数) でだけ使う値 `MkW 5` (`Is (W n Int) (MkW 5)`)、分岐が 1 つの `match`)。
- `tests/cirkalang/fail/type/implicit_value_erased.cirka` (v2) と `implicit_value_erased_legacy.cirka` (legacy): 関数の場合。
- `tests/cirkalang/fail/type/impl_value_inferred.cirka` (v2) と `impl_value_inferred_legacy.cirka` (legacy): `impl` のメソッドの
  場合 (インスタンスの E0304 の案内も確かめる)。

## メモ

- 再現手順の `f` は、`{ω n : Int}` と束縛すれば (v2 は `many n : Int`) 通る。
