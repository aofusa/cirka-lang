# BUG-0117: 単一化で解いた暗黙の引数の洗練が、呼び出しの所で証明も検査もされない

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0307 のレビュー (Phase 1-4 Unit S3。指摘 A3 = B1)
- 関連: FEAT-0307, BUG-0121, BUG-0075, FEAT-0305

## 現象

関数やコンストラクタの暗黙の仮引数 (前提条件 `{u : () | p}` を除く) の種を部分集合型にすると、本体ではその洗練が成り立つと
仮定される (`Walker::fresh` が束縛子の型の部分集合型の層をすべて仮定する) が、呼び出しの所では、単一化で見つけた引数を
洗練に対して証明も検査もしなかった (`insert_implicits` は印のないメタ変数を作るだけ)。BUG-0121 (`impl` の変数) と同じ種類の穴。
`--contracts=verify` でも `check` でも通り、0 で除算した。

未決事項 25 (測度が仮引数の洗練を仮定する) は、この穴を自己呼び出しの暗黙の引数で使えた (FEAT-0307 のメモ)。

## 再現手順

```
-- syntax: legacy
module Main
data Tagged (n : Int) (a : Type) = MkTagged a
pickF : {0 n : {x : Int | x > 0}} -> Tagged n Char -> (d : {y : Int | y == n}) -> Int
pickF t d = divNZ 100 d
main : IO ()
main = printInt (pickF (MkTagged 'y' : Tagged 0 Char) 0)
```

`?n := 0` (単一化) に義務がなく、`pickF` の中では `d == n` と仮定した `n > 0` から `d /= 0` が出るので、`cirka check` が通り、
実行すると検査のない `quot_nz 100 0` を実行した (`{ω n : …}` も、v2 の `[implicit n : refined(…)]`・`[many n : …]` も同じ)。

種の内側の洗練 (`{ω g : Int -> {r : Int | r > 0}}`・`{0 xs : List ({d : Int | d /= 0})}`) は、層の印では検査できない
(引数の値は単一化で見つかるので、強制子も要素の印も付かない)。

## 期待される動作

暗黙の引数の洗練は、明示的な引数と同じく、見つかった所で証明する (`verify`)。示せなければ `--contracts=check` で実行時に
検査し、検査が走らない所 (型の中など) では E0501。種の内側の洗練は検査できないので書けない (位置付きの診断)。

## 原因

`Elab::insert_implicits` が、前提条件でない暗黙の仮引数に、印のないメタ変数を渡していた。洗練の印は `check_refined`・
後で決まるリテラル・`prove_precondition` でしか作らない。

## 修正

- [x] 回帰テストを追加 (legacy と v2。`verify` の成功と失敗、`check` で止まること、E0501、E1264 をすべての契約の様式で、
  ゼロコスト)
- [x] 修正

2026-12-22 (FEAT-0307 の Unit S3 の修正) に直した。

- `insert_implicits` は、暗黙の仮引数の種の部分集合型の層 (型の別名を展開して探す、`refinement_layers`) ごとに、メタ変数に
  印 `primRefine {a} p site ?m` を付けて渡す (`Elab::implicit_marks`)。型の具体化には印のないメタ変数の値を使う
  (`primRefine` は値に評価されるので同じ)。消去される仮引数は、適用が走れば適用の前で検査する印 (`RefineSite::hoist`、
  BUG-0075)、走らなければ「決して走らない」印 (`erased`)。消去されない (`ω`) 仮引数の印は、値と一緒にその場で検査する。
- 印の義務は明示的な引数と同じ: `verify` で E0501 (「the refinement `0 > 0` does not hold」)、`--contracts=check` で示せなければ
  W0507 と実行時の検査 (「contract violated in `Main.main`: n > 0」で終了コード 1)、検査が消去される変数を使えば E0501
  (「it uses the erased `m`」)、型の中なら E0501 (「the value is erased」)。示せた印と `--contracts=off` には何も足さない。
- 種の内側の洗練 (層を外した基の型に洗練がある) は E1264「a refinement inside the type of an implicit parameter is not
  checked」(ラベル「a refinement inside the type of an implicit parameter」、注「an implicit argument is found by
  unification, where only the refinements of its whole type are checked: the refinement `…` would not be」、案内「make the
  parameter explicit (`(x : …) ->`): an explicit argument is checked against its type where it is given」。v2 の案内は「(in
  the parentheses of `fn`)」)。BUG-0114 の E1263 と同じく、メタ変数が解けた後 (推敲の最後) に宣言の所で調べる
  (`InstanceSite::ImplicitParam`)。暗黙に束縛される変数 (legacy の自由変数) の種も同じ。制約 (トレイト) の仮引数は E1263 の側。
- コンストラクタの型の暗黙の仮引数 (データ型の仮引数) にも印が付く。データ型の仮引数の値は型を書いた所で検査済みなので、
  普通は証明できる。
- テスト: `verify/pass/refined_implicits{,_v2}`、`verify/fail/refined_implicits{,_v2}`、
  `fail/refine/refined_implicit_types{,_v2}` (`cirkalang_refined_instances_in_every_mode` で `check`・`off` も同じ出力)、
  `cirkalang_erased_arguments_checked_at_run_time` に `contracts/refined_implicits_check{,_v2}` (W0507 が 2 つ、入力 7 で
  正常終了、0 と -7 でそれぞれ一つの検査が失敗、ネイティブも同じ)、`cirkalang_checks_cannot_use_erased_variables` に
  `contracts/refined_implicits_never_checked{,_v2}` (E0501 が 2 つ、W0507 なし)、`cirkalang_refined_values_cost_nothing` に
  `contracts/refined_implicits{,_v2}` と `_none` の版 (MIR と LLVM IR が洗練のない版と同じ)。

## メモ

- 未決事項 29 (関数の変数の呼び出しの結果の洗練を仮定する) への影響: 関数の型の暗黙の仮引数は、本体で名前を使えない
  (「`g` is not defined」、E1101) ので、実行時に計算される呼び出しにならない。種の内側の洗練が E1264 になったので、
  単一化で解いた関数の値の結果の洗練を仮定することもない。
- 種の内側の洗練を、見つかった引数の型と比べて (ADR-157 の強制子や要素の印で) 検査することは v0.1.X に送る。
