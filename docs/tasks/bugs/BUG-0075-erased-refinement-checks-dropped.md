# BUG-0075: `--contracts=check` が消去される引数の洗練を W0507 で「実行時に検査する」と言いながら検査しない

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0305 (v2 の `requires` を関数全体の事前条件にする調査)
- 関連: FEAT-0305, FEAT-0233, FEAT-0234

## 現象

多重度 0 の仮引数の部分集合型 (legacy の `requires` が最後の明示的な仮引数を洗練し、それが消去される仮引数のとき・v2 の
`erased n : refined(k : Int | k > 0)`) を示せないと、`--contracts=check` は W0507 (「checked at run time」) を出すが、
実行時には検査しない。印 `primRefine` は消去される引数の中で `checkContract` に置き換わり、引数ごと lowering で消える。
違反しても止まらず、関数の本体はその洗練を仮定したまま実行される (本体が洗練で証明した除算・添字の検査の除去は、検査なしに
実行される)。

```text
$ cirka run --contracts=check Main.cirka
warning[W0507]: checked at run time: cannot verify the refinement `a > 0`
 --> Main.cirka:8:18
  |
8 | useIt a = pick a Z
  |                  ^ in `Main.useIt`
-3
```

(`useIt (0 - 3)` は `a > 0` に違反するので、「contract violated in `Main.useIt`」で止まるはず。)

型の中・`let 0` の値など、消去される位置の値の洗練も同じく検査ごと落ちる (`RefineSite::erased`)。

v2 の `requires` (FEAT-0305、12-cirkalang.md §9.1 の設計判断 25) は、証明の引数が消去されるので適用の前の正格な `let` で
検査する (`--contracts=check` で検査が落ちない)。呼び出し側の消去される変数を使う検査は E0501 にした。

## 再現手順

```cirka
module Main

pick : (x : Int) -> (0 n : Nat) -> Int
  requires x > 0
pick x n = x

useIt : Int -> Int
useIt a = pick a Z

main : IO ()
main = printInt (useIt (0 - 3))
```

v2 (`cirka run --syntax=v2 --contracts=check`。`3` を出力する):

```cirka
fn half(erased n : refined(k : Int | k > 0), x : Int) -> Int { x }

fn useIt(a : Int) -> Int { half a 3 }

fn main() -> IO () { do { printInt (useIt (0 - 3)) } }
```

```sh
cirka run --contracts=check Main.cirka
```

## 期待される動作

W0507 を出した義務は実行時に検査する。述語が実行時の値だけを使うなら (上の 2 つ)、v2 の `requires` と同じく消去される
引数の外 (適用の前) で検査する。述語が消去される値を使って検査できないなら、`check` でも E0501 にする (W0507 で検査すると
言わない)。

## 原因

`cirkalang-check` の `refine::check` は、`RefineSite::erased` の印 (消去される引数・位置) を、示せなければほかの印と同じく
W0507 にして `unproved` に入れる (実行時に使えない消去される変数の E0501 は、消去されない印だけに出す)。`refine::insert` は
印を `checkContract` に置き換えるが、消去される引数の中なので lowering が引数ごと捨てる。

## 修正

- [x] 回帰テストを追加 (legacy と v2。`--contracts=check` で止まること・E0501)
- [x] 修正

2026-12-21 (FEAT-0307 の Unit S3) に直した。

- 推敲 (`cirkalang-elab`) は印 (`RefineSite`) に二つを分けて記録する。`erased` は「検査がその場所では決して走らない」(型の中・
  `let 0` の値・型である定義・消去される引数の中の値、または走らない適用の消去される引数)。新しい `hoist` は「印の付いた値が
  適用の消去される引数そのもの (事前条件を含む)」。`infer_app` が消去される引数を検査するとき、直接の引数であることと適用が
  走るかを渡し (`Elab::direct_arg`・`direct_now`)、その引数の部分集合型のすべての層の印 (型の別名の層、後で決まる整数
  リテラルの洗練、late value の印) が受け取る。引数の中の値 (`half (if c then a else 1) 3` の `a`) は受け取らない。
- 検査 (`cirkalang-check`) は、示せない `hoist` の印を (`--contracts=check` と、決められない義務 W0503 で)、v2 の事前条件と
  同じく適用の前の正格な `let pre$ = checkContract {a} p msg v in …` で検査する (`refine::insert`)。引数には印を外した値を
  残す (lowering が捨てる)。この検査は実行時のコードなので、述語か値が消去される変数を使えば E0501 (「the refinement `m > 0`
  cannot be checked at run time: it uses the erased `m`」)。
- 走らない印 (`erased`) が示せなければ、W0507 ではなく E0501:「the refinement `a > 0` cannot be checked at run time: the value
  is erased」(事前条件は「the application is erased」、検査されない述語の中の印は「it is in a predicate that is not checked at
  run time」)。反例の注は残し、案内は「prove it: add a condition (`if`), or require it of the caller (`requires`); an erased
  value is not computed at run time, so it cannot be checked then」。`verify` では今までどおり E0501 (cannot prove …)。
- 示せた印と `--contracts=off` には何も足さない (MIR と LLVM IR は洗練のない版と同じ)。
- テスト: `cirkalang-check` の `unproved_erased_arguments_are_checked_before_the_application`、`cirkalang-elab` の
  `erased_arguments_are_checked_before_the_application`。統合テスト `cirkalang_erased_arguments_checked_at_run_time`
  (`contracts/erased_args_check{,_v2}.cirka`。W0507 が 4 つ、入力 7 で正常終了、1・25・3・17 でそれぞれ一つの検査
  (legacy の `requires` が洗練する消去される最後の仮引数、消去される部分集合型の仮引数、二層の型の別名の内側と外側) が
  「contract violated in `Main.main`: …」で終了コード 1、ネイティブも同じ)。`cirkalang_checks_cannot_use_erased_variables`
  に `contracts/erased_args_never_checked{,_v2}.cirka` (E0501 が 6 つ: 消去される変数を使う検査 2 つ、消去される引数の中・
  `let 0`・型の中の値 3 つ、型の中の適用の事前条件 1 つ。W0507 なし)、`cirkalang_refined_values_cost_nothing` に
  `contracts/erased_args{,_none}.cirka` (`off`・`verify`・`check` で MIR と LLVM IR が一致し、同じ出力) を加えた。

2026-12-22 (Unit S3 のレビューの指摘 A1) に、もう一つの経路を直した。適用の頭が強制子を付けた関数の値 (型を注釈した頭
`(half : (0 m : {k : Int | k > 1}) -> Int -> Int) (12 - n) 4`、`primCoerce {a} {b} w f …`) のとき、`refine::insert` は
`primCoerce` 自身の引数の後の引数をそのまま辿り、適用の前の `let pre$` を作らなかった。W0507 (と W0503) は実行時に検査すると
言うのに、検査は消去される引数の中に残り、lowering が引数と一緒に捨てた。`Insert::app` は強制子の値を頭として、その後の
引数を他の適用と同じく扱う (検査を適用の前に出す)。テスト: `cirkalang_erased_arguments_checked_at_run_time` に
`contracts/erased_args_coerced{,_v2}` (W0507 が 1 つ、入力 7 で正常終了、11 で「contract violated in `Main.main`: (12 - n)
> 1」で終了コード 1、ネイティブも同じ)。単一化で解いた暗黙の引数の印 (BUG-0117) も同じ `hoist` の印になる。

2026-12-22 (Unit S3 のレビューの指摘 B3・B9) に、テストを足した。実行されない検査の述語の中の印 (`requires` の述語が使う別の関数の
事前条件。型の中の適用) は、E0501「… cannot be checked at run time: it is in a predicate that is not checked at run time」
(案内「the predicate it is in is not computed at run time, so it cannot be checked then」) で、`cirkalang_marks_in_unchecked_predicates_are_never_checked`
が `contracts/erased_args_nested_never_checked{,_v2}.cirka` で固定する。消去される引数の検査のコストゼロは、v2 でも
`contracts/erased_args_v2{,_none}.cirka` を `cirkalang_refined_values_cost_nothing` に加えて固定する。

案: 消去される引数の印は、適用の前の正格な `let` に検査を出す (v2 の事前条件の `refine::insert` と同じ。印の値は消去されるので
`checkContract {a} p msg v` の値を引数の代わりに使えない)。述語が消去される値を使えば E0501 (FEAT-0305 で加えた
「cannot be checked at run time: it uses the erased `m`」)。型の中など消去される位置の印は、検査できないので E0501 か、
W0507 の文言を変える。

## メモ

- FEAT-0305 の調査で、legacy の `requires` (最後の明示的な仮引数の洗練) が最後の仮引数が消去される関数で検査を失うことの
  一部として見つけた。v2 の `requires` を関数全体の事前条件にした理由の一つ (ADR-156)。
- 既知の限界 (Unit S3): 適用の前で検査する引数の値の中の印 (`total` な `idPos` を使う `half (idPos a) 3` の、`idPos` の仮引数の印) は、前の検査が値を
  計算するときにも走らない印として扱うので、示せなければ `check` でも E0501 になる (健全な側の扱い)。
