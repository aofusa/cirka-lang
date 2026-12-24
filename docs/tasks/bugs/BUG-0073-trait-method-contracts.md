# BUG-0073: `trait` のメソッドと `effect` の操作の契約・部分集合型が内部エラーか誤った診断になる

- 状態: done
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

- [x] 回帰テストを追加 (`trait` のメソッドの部分集合型の仮引数・結果・`ensures`・legacy の `requires`、legacy の `effect` の
      操作の `requires`。両方の構文)
  - 一部済み (FEAT-0305 の前方参照の作業で): 関数やトレイトのメソッドを使う部分集合型の仮引数と legacy の `requires` は
    `tests/cirkalang/fail/type/trait_method_refinement{,_v2}.cirka` (`>`)・`trait_method_uses_function.cirka` (関数) と
    `cirkalang-elab` の `trait_methods_cannot_refine_with_functions` (関数とメソッド)。
  - 残り (FEAT-0307 の Unit S3): `ensures` の E1121 の後に E1200 が続かないことは `fail/type/trait_method_ensures{,_v2}.cirka`、
    legacy の `effect` の操作の `requires` は `fail/effect/requires.cirka` と `cirkalang-syntax` の
    `effect_operations_have_no_preconditions`、primitive だけのメソッドの洗練が契約になることは
    `run/v010/trait_method_contracts{,_v2}.cirka` (通るもの) と `verify/fail/trait_method_contracts{,_v2}.cirka` (成り立たない
    もの)。
- [x] 修正
  - 一部済み: 関数やトレイトのメソッドを使うメソッドの部分集合型・legacy の `requires` は、内部エラーでなく位置付きの E1121
    (`` `>` cannot be used in this type ``。メソッドの型は、関数とトレイトのメソッドを型で使えるようになる前に検査するので、
    どちらも使えない) になった。
  - 残り (2026-12-21、FEAT-0307 の Unit S3):
    - (a) `ensures` の E1200: 述語のラムダを推論する `infer_lam` は、結果の型をメタ変数にして検査する。本体の推敲で誤り
      (E1121) が出てメタ変数が解けていなければ、誤りの値に解く。述語の型は分からないので、`Bool` との不一致 (内部の形の型を
      表示した E1200) を重ねて報告しない。E1121 だけが出る。
    - (b) legacy の `effect` の操作の `requires` は、v2 と同じ E1008 (「an operation of an `effect` has no precondition」、
      ラベルは `requires` に「a precondition, which the callers of a function prove」、案内「write a function with the
      precondition that performs the operation」)。パーサは `effect` の宣言の中であることを覚え、その `requires` を最後の
      仮引数の洗練にしない (述語を推敲しないので、E1121 も出ない)。
    - (c) 関数もトレイトのメソッドも使わない (`primLeInt` のような primitive だけの) メソッドの洗練は、すでに関数の契約と
      同じく働いていた (Unit S3 の開始時の HEAD c3629f0 で確かめた)。テストで固定した: 呼び出し側の義務 (仮引数の部分
      集合型・legacy の `requires`。`sz 3 0` は「the refinement `1 <= 0` does not hold」)、実装の仮定 (`impl` のメソッドは仮引数
      の洗練を仮定する。反例は `k = 1`)、実装の結果の義務 (部分集合型の結果・`ensures`)、呼び出し側の仮定 (結果の洗練で
      `divNZ 100 (sz 3 n)` が通る)。`--contracts=check` では、示せない義務が実行時の検査になる (W0507)。v2 のメソッドは
      `requires` を持たない (E1008) ので、部分集合型の仮引数で書く。
      `--contracts=check` の実行時の検査は `contracts/trait_method_contracts_check{,_v2}.cirka` を
      `cirkalang_function_results_and_method_contracts_checked_at_run_time` が、インタプリタとネイティブで固定する (引数の義務と
      `impl` の結果の義務が破れると終了コード 1)。(b) の E1008 は、`requires` がいくつあっても操作ごとに 1 つ (v2 と同じ)。
    - (d) 関数やトレイトのメソッド (`>`・`==` など) を使うメソッドの洗練は E1121 のまま。§9.1 の未決事項 26 (関数とトレイトの
      メソッドを型で使う順序) と合わせて v0.1.X に送る (`spec-v0.1.0.md` の対象外)。

## メモ

- 一部修正 (2026-12-10、FEAT-0305 の前方参照と同時、ADR-155): 原因の一つは `data_cons` が、部分集合型を含む構築子の型の
  E1121 を捨てること (構築子は関数の型の後に `refined_cons` でもう一度推敲するため)。`trait` の辞書の構築子も捨てていたが、
  メソッドの選択子の型は `refined_cons` より前に `trait_item` が一回目の型 (誤りの項を含む) から作るので、診断のない誤りの項が
  残り TT Lint の内部エラーになった。辞書の構築子では E1121 を捨てないようにした。残り: 関数もトレイトのメソッドも使わない
  (primitive だけの) 述語のメソッドの洗練を呼び出し側の義務・実装の仮定にするか (または位置付きで拒否するか) の決定と実装、
  `ensures` の E1200 (いまは E1121 と並んで出る)、`effect` の操作の `requires` を v2 と同じ「操作は事前条件を持たない」診断に
  すること (E1121 の文は新しくなり、関数の型より前に検査する宣言であることを言うようになった。FEAT-0305 のレビューで、`>`・
  `==` のようなトレイトのメソッドも同じく使えないことを注と案内で言うようにした)。
- v2 の `requires` の E1008 のテストは `cirkalang-syntax` の `v2_errors_point_to_the_v2_forms` と
  `fail/syntax-v2/contracts.cirka`。
- 終了 (2026-12-21、FEAT-0307 の Unit S3): 上の「修正」の (a)〜(c) で直した。(d) 関数やトレイトのメソッドを使うメソッドの
  洗練 (E1121) は、§9.1 の未決事項 26 と合わせて v0.1.X に送った。
