# BUG-0081: トレイトで多相な関数を洗練型で具体化すると、結果も洗練された値として扱われる

- 状態: done
- 重大度: critical
- 発見箇所: FEAT-0306 (BUG-0074 の修正の設計)
- 関連: BUG-0074, BUG-0080, FEAT-0306, FEAT-0232, FEAT-0210

## 現象

トレイトの制約を持つ多相な関数 (`sum : Num a => List a -> a`) を、洗練型の値 (`ys : List {d : Int | d /= 0}`) に使うと、型の
変数 `a` が `{d : Int | d /= 0}` になり、結果 (`sum ys`) も `d /= 0` を満たすものとして扱われる。実際の結果はトレイトの実装
(`Num Int` の `+` と `fromInt 0`) が作る値で、洗練を満たすとは限らない (`sum [1, -1]` は `0`)。受け取った側は洗練を仮定する
ので、`divNZ 10 (sum ys)` が 0 の検査なしに除算する。`--contracts=verify` でも診断なしに通り、`check` でも実行時の検査が
入らない:

```text
$ cirka check Main.cirka
(診断なし。終了コード 0)
$ cirka run Main.cirka
(SIGFPE で終了。終了コード 136)
```

v2 (`fn f(ys : List (refined(d : Int | d /= 0))) -> Int { divNZ 10 (sum ys) }`) も同じ。同じ仕組みで、`Data.Array.index` の
添字の洗練を満たすものとして扱われた値は検査なしに配列を読む (範囲外を読みうる)。

型の変数を洗練型で具体化するのは、トレイトのない多相な関数 (`head`・`id`) では正しい: 結果は引数の値そのもので、洗練を
満たす。トレイトのメソッドは型の値を新しく作るので、具体化した型の洗練を保たない。

## 再現手順

```cirka
module Main

total
f : List ({d : Int | d /= 0}) -> Int
f ys = divNZ 10 (sum ys)

main : IO ()
main = printInt (f [1, -1])
```

```sh
cirka run Main.cirka                     # Z3 があっても診断なしに通り、0 で除算する
cirka run --contracts=check Main.cirka   # 同じ
```

## 期待される動作

トレイトの制約を持つ多相な関数の型の変数を洗練型で具体化するときは、洗練を落とした基の型で具体化する (結果は基の型で、
洗練が要る所では義務になる: `divNZ 10 (sum ys)` の `sum ys` は `d /= 0` を示す義務を持ち、示せなければ E0501)。

## 原因

`{x : A | p}` は `A` に簡約される型 `subsetOf A p` (spec-v0.0.4.md §3) なので、インスタンスの探索は `Num {d : Int | d /= 0}`
を `Num Int` の実装で解く。型の変数 `a` は引数の型 (`List {d : Int | d /= 0}`) から洗練型のまま解かれ、結果の型 `a` も洗練型に
なる。推敲器は推論した型の一番外の洗練だけを落とし (`unrefine`)、型の変数に入った洗練は落とさない。

## 修正

- [x] 回帰テストを追加 (上の例と v2。`verify` と `check`。別名 (`List nz`)・別名の別名 (`nz2 = nz`)・入れ子 (`g ys` の要素)・
  添字 (`A.index arr (sum xs)`))
- [x] 修正

FEAT-0307 Phase 1-4 の決定 (12-cirkalang.md §9.1 の未決事項 28・30) のとおり、トレイトの制約が対象とする型のメタ変数を
「基の型だけを取るメタ変数」(base-only) にした。インスタンスは基の型で選ばれ、メソッドは洗練を検査せずに型の値を作る
(`x - x`・`fromInt 0`) ので、そのメタ変数は洗練のない型で解く。`sum ys` (`ys : List {d : Int | d /= 0}`) の型の変数は
`Int` になり、結果は `Int` の値として、洗練が要る所 (`divNZ 10 (sum ys)`) で義務になる (`verify` で示せなければ E0501、
`check` では実行時の検査)。

### 規則

- 印を付ける所: 関数の型の暗黙の引数を入れる所 (`elab.rs` の `insert_implicits`) で、トレイトの束縛子 (制約) の型にある
  未解決のメタ変数をすべて base-only にする (`Ev::mark_base_only`、`Metas::base_only`)。整数リテラルの型の `Num` の目標が
  メタ変数のために保留になるとき (`check_int`) も同じ。型の分からない整数リテラルの目標 (`Goal::Int`) には付けない。
- 印を付ける途中でフロントエンドのスタックの予算 (BUG-0070) が尽きたら、評価の燃料切れ (E1220) にする (Unit S2 の
  レビュー。前は黙って止まり、深い所のメタ変数が洗練型を取れた)。
- 解く所 (`eval.rs`):
  - base-only のメタ変数は、どこかに洗練を持つ型では解かない (`Ev::solve` が `Mismatch`)。洗練は型の別名を展開して、
    型の構成子・構築子・中立項の引数、関数の型、ラムダの本体、変数で止まった照合の中まで探す (`Ev::refined_anywhere`)。
    すべての引数に適用されていない型の関数 (`Wrap nzOf` の `nzOf`、`nzOf _ = {d : Int | d /= 0}`) は、本体が洗練を
    与えれば洗練を持つ (`Ev::type_function_value`。インスタンスの探索が実装の制約 `Dflt (f Int)` でそれを適用する)。
    変数で止まった照合は、環境に洗練があるか、選択肢の中の大域が洗練を与えるとき (`subsetOf`、または本体が洗練を与える
    型の定義。`Ev::gives_refinement`) だけ洗練を持つ: 自分と洗練のない型だけを使う再帰する型の関数 (`tuple (S n) = Pair
    Int (tuple n)`) は持たない (Unit S2 のレビュー。前は型の定義の名前があれば洗練ありとし、`Count (tuple n)` が E1263、
    `count t` が E1200 になった)。この不一致の後は一階の近似 (`first_order`) を試さない (部分的な解を残さない)。
  - 対称な比較 (`Ev::unify`) で base-only のメタ変数と一番外が洗練の型を比べると、`solve` の不一致の後、定義の展開
    (lazy delta) で基の型と比べるので、メタ変数は基の型で解ける (`?a =? {d : Int | d /= 0}` は `?a := Int`)。
  - 期待する側の base-only のメタ変数を部分型の比較で解くときは、値をそのまま使える範囲で洗練を落とした型で解く
    (`Ev::sub_flex`・`Ev::strip_refinements`): 型そのものの洗練と、共変な引数の中の洗練 (`List {d : Int | d /= 0}` は
    `List Int`)。共変な位置で期待する側が base-only のメタ変数で、値の側が洗練型なら、その基の型と比べる (`Ev::sub_co`)。
  - 不変・反変な位置で洗練型と比べると不一致 (`Ev::unify_refined`)。
  - 解に現れるメタ変数も base-only にする (`solve`・`prune`・`prune_meta_var` の後の `propagate_base_only`)。
- 既定 (`coerce.rs` の `give_defaults`): 関数の値の洗練だけが解くメタ変数 (FEAT-0306 の項目 1) が base-only なら、洗練を
  すべて落とした型 (`strip_refinements(.., true)`) を既定にする。前の特別扱い (`trait_goal_on`。保留中のトレイトの目標に
  現れるかを探していた) は、この印に置き換えて除いた。
- 未決事項 30 は決定のとおり基の型のまま: `fst (both (divNZ 10) (\d => d * 2) 5)` (`both : (a -> b) -> (a -> c) -> a ->
  (b, c)`) の `a` は既定で `Int` になり、spec の例 `sumBoth (divNZ 10) (\d => d * 2) 5` (`sumBoth : (a -> Int) -> (a -> Int)
  -> a -> Int`) の `a` はラムダの結果 (`d * 2 : Int`。`*` の `Num` の型は base-only) から `Int` に解ける。どちらも `divNZ 10`
  は `Int -> Int` の所で使われる (`verify` で E0501、`check` で実行時の検査)。ラムダの束縛子に洗練を注釈すれば `a` は
  洗練型になり、通る。
- `Send` を除くすべてのトレイトの制約に当てはまる (`Eq`・`Ord`・`Show`・`Has`・`Unbox` も)。`Send` は決定 (すべての制約)
  からの逸脱 (Unit S2 のレビュー): `Send` はインスタンスで選ばず型の構造から決まり (spec-v0.0.5.md §1.1、`send_check`)、
  メソッドもないので、洗練を検査しない値を作らない。印を付けると `newMVar 5` を `IO (MVar nz)` で使えず (`MVar` は不変
  なので E1200)、洗練された値を `MVar`・`Chan`・`Mutex` に入れられなかった。BUG-0114 の E1263 も `Send` の制約には
  出さない。

### 診断

新しい診断はない。基の型だけのメタ変数が洗練型と合わずに E1200 になるときは、注記と案内を足す (`coerce.rs` の
`base_only_note`。両方の構文で同じ文)。注記はメタ変数を表示せず (`_` としか出ない)、制約のトレイトと、その制約を型に
持つ適用した大域の名前を言う (Unit S2 のレビュー。前は ``the type `_` here is what the constraint `Dflt (_ _)` is about``)。
BUG-0114 のテスト `fail/refine/refined_instances.stderr` から:

```text
error[E1200]: type mismatch
  --> tests/cirkalang/fail/refine/refined_instances.cirka:45:11
   |
45 | firstNZ = dflt
   |           ^^^^
   = note: expected `List {d : Int | d /= 0}`
   = note:    found `_ _`
   = note: expected (unfolded) `List Int`
   = note:    found (unfolded) `_ _`
   = note: a type here is what the constraint `Dflt` of `dflt` is about: such a type has no refinements, as instances are chosen by base types and the values that the methods make are not checked against a refinement
   = help: give the value a type without the refinement here, and check the refinement where it is needed (with `if`)
```

適用した大域が分からない制約 (`do` の `>>=` の `Monad`) では ``a type here is what a trait constraint is about``
(`fail/refine/base_only_invariant.stderr`)。

(`_ _` は文脈の変数に適用したメタ変数の今までの表示。`(unfolded)` の 2 行は FEAT-0262 の今までの注記で、展開した型の
表示では洗練が落ちる。)

### テスト

- `tests/cirkalang/verify/fail/trait_results{,_v2}.cirka`: 直接・別名・別名の別名・入れ子・添字の 5 つが E0501。
- `tests/cirkalang/contracts/trait_results_check{,_v2}.cirka` (`cirkalang_refined_values_checked_at_run_time`): 同じ 5 つが
  `check` で実行時の検査 (W0507) になり、入力 7 で動き、入力 1・2・3・4・9 でそれぞれの検査が終了コード 1 で止める
  (インタプリタとネイティブ)。
- 未決事項 30: `verify/fail/trait_defaults{,_v2}` (上の 2 つが E0501)、`verify/pass/trait_defaults{,_v2}` (束縛子に注釈した
  ものが通る)、`contracts/trait_defaults_check{,_v2}` (`check` で `both` と `sumBoth` の両方: 入力 5 は動き、0 は `both` の
  検査が、1 は `sumBoth` の検査が止める)。
- `run/v010/trait_refined_values{,_v2}`: 洗練された値を基の型のトレイト (`sum`・`product`・`show`・`==`・`max`・利用者の
  トレイト・`Has (Reader Int)` の handler) に渡すものと、制約のない関数で洗練を保つものは今までどおり動く。
- `contracts/refined_values{,_none}.cirka` (`cirkalang_refined_values_cost_nothing`): `sum` の結果を `if` で確かめてから渡す
  関数 `divSum` を足し、洗練のない版と MIR・LLVM IR が同じままであることを確かめる (期待する出力に 1 行足した)。
- `fail/refine/base_only_invariant{,_v2}` (`cirkalang_refined_instances_in_every_mode` で全モード): 下の限界の E1200 を
  固定する (制約のある関数が作る不変な型 `Cell nz`、`UArray nz`、`Either nz Int` の `do`、`Eff (State nz :: es)`)。
- `run/v010/send_refined{,_v2}`: `newMVar`・`newEmptyMVar`・`newChan`・`newMutex` で洗練された値の `MVar`・`Chan`・`Mutex`
  を作って使う (`Send` の逸脱)。
- `run/v010/type_functions_under_constraints{,_v2}`: 再帰する型の関数 (`tuple`) を制約に書き、そのメソッドを使う。
- 単体テスト: `cirkalang-elab` の `trait_constrained_metas_take_base_types`・`trait_constrained_metas_take_no_refinements`・
  `trait_constrained_defaults_are_base_types`・`send_constraints_keep_refined_types`・`literal_goals_and_refinements`
  (保留になる整数リテラルの `Num` の目標の印)・`refinements_in_type_functions_choose_no_instances`・
  `recursive_type_functions_are_not_refinements`・`base_only_marking_stops_at_the_stack_budget`、`cirkalang-check` の
  `results_of_trait_constrained_functions_are_not_trusted`。

既存のテストの期待出力は、`fail/refine/refined_instances{,_v2}.stderr` の E1200 の注記の文 (上の診断) だけが変わった。

### 限界

- 決定のとおり、制約のある関数の結果は洗練を持たない: `Ord a` を取る `maximum`・`sort` や `keepAll : Ord a => List a ->
  List a` に洗練された要素のリストを渡すと結果は `List Int` で、`List nz` として使うと E1200。洗練を保ちたいときは制約の
  ない関数にするか、結果を `if` で確かめる。
- 洗練を落とせない所 (不変な型の引数、値の型を洗練のある型と比べる所) では、制約の型に洗練型を使えず E1200 になる:
  制約のある関数が作る不変な型 (`mkCell : Eq a => a -> Cell a` を `Cell nz` で)、`UArray nz` (`Unbox`。`zeros` はどの
  要素型の配列も作り、その語に洗練は検査されないので、`Unbox` を外すと健全でない)、型に洗練のあるモナドの `do`
  (`Either nz Int`。`>>=` の `Monad m` の `m` が `Either nz`)、効果の状態 (`Eff (State nz :: es)`。`get` の
  `Has (State s) es`)。`fail/refine/base_only_invariant{,_v2}` に固定した。`Send` (`MVar nz` など) は上の逸脱で使える。
- `Has` の制約の効果の型も基の型だけ (洗練を書けば BUG-0114 の E1263)。
- 洗練の層でインスタンスを照合すること (受け取るだけのトレイトでは洗練を保つ) は BUG-0114 と同じく v0.1.X に送る。

## メモ

- FEAT-0306 の調査 (BUG-0074 の設計) で見つけた。FEAT-0306 では直さない。
- FEAT-0306 の項目 1 のレビューで、項目 1 の洗練された既定 (関数の値の洗練だけが解く型の変数) がこの仕組みを新しい所に
  広げていたのを塞いだ (7b1cd19): その型の変数に照合した型の分からない値 (`map (divNZ 10) [5 - 5]` の `5 - 5`・`sum [1, -1]`)
  は基の型で型を付けて洗練を印にし、既定を与える時にトレイトの制約を持つ型の変数 (`flip map [1 - 1] (divNZ 10)`) には基の
  型を既定にする。この結果、項目 1 の前に通っていた `flip map [1 - 1] (divNZ 10)` は E0501 になった (以前はこの仕組みで
  通り、0 で割った)。利用者が洗練型を書いて具体化する上の再現手順は直っていない。12-cirkalang.md §9.1 の未決事項 30 は、
  これを直せばトレイトの制約のある型の変数にも洗練された既定を与えられるというもの。
- FEAT-0307 Phase 1-4 の Unit S1 (BUG-0082 の修正) で検査器が型の別名を展開して洗練を仮定するようになり、この穴は別名で
  書いた洗練にも及ぶようになった: `nz : Type; nz = {d : Int | d /= 0}` で `f : List nz -> Int; f ys = divNZ 10 (sum ys)` は、
  前は (検査器が結果の型 `nz` を展開しなかったので偶然) E0501 だったが、今は証明され、`f [1, -1]` が 0 で除算する。直す時の
  回帰テスト (`verify` と `check`、legacy と v2) には、別名で書いたもの (`List nz`) と別名の別名 (`nz2 = nz`) も含めること。
  メタ変数の解から洗練を落とす時は、別名も展開して落とす (Phase 1-4 の決定のとおり)。
- インスタンスの解決が実装の頭と制約の引数の洗練を落として照合する穴は、メタ変数を通らないので、この修正 (制約を持つ暗黙の
  引数のメタ変数を基の型だけにする) では塞がらない。BUG-0114 に分けた。
- Unit S2 のレビュー (独立した 2 本) の指摘で、`Send` を印の対象から外し (規則の逸脱)、型の関数の本体の洗練 (`Wrap
  nzOf`)・再帰する型の関数・スタックの予算・E1200 の注記の表示を直し、`sumBoth` の `check` のテストと限界の固定のテストを
  足した。
