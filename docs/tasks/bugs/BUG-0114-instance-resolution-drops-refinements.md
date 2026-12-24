# BUG-0114: インスタンスの解決が洗練型を基の型として照合し、洗練された実装が洗練のない目標に答える

- 状態: done
- 重大度: critical
- 発見箇所: FEAT-0307 Phase 1-4 Unit S1 (BUG-0080・BUG-0082 の修正) のレビュー
- 関連: BUG-0081, BUG-0121, BUG-0080, FEAT-0307

## 現象

トレイトの実装の頭に洗練型を書くと (`impl Consume ({d : Int | d /= 0})`)、その実装は洗練のない目標 (`Consume Int`) にも
選ばれる。メソッドの本体は仮引数の洗練 (`d /= 0`) を仮定するので、洗練を満たさない値が検査なしにメソッドに渡る。
`--contracts=verify` (Z3 あり) でも `check` でも診断なしに通り、`divNZ` の証明済みの除算 (`primDivProved`、検査なし) が
0 で除算する。下の 1 つ目は未定義の値を印字して終了コード 0 で終わる (実行ごとに値が変わる):

```text
$ cirka run Main.cirka
12653242089488
$ cirka run --contracts=check Main.cirka   # 実行時の検査も入らない
14850788950032
```

逆向きも同じ: 制約の引数に洗練型を書くと (`Dflt (List {d : Int | d /= 0})`)、洗練のない実装 (`impl Dflt (List Int)`) が
その目標を解き、受け取った側は要素の洗練を仮定する。下の 2 つ目は `verify` でも `check` でも SIGFPE で終わる (終了コード
136)。効果の `Has` の解決 (`effect_rel`) も同じ仕組みで、読んだ
範囲では `Has (Reader {d : Int | d /= 0}) es` が `Reader Int` の handler の `here` で解かれる。

## 再現手順

```cirka
module Main
trait Consume t where
  consume : t -> Int
impl Consume ({d : Int | d /= 0}) where
  consume d = divNZ 10 d
main : IO ()
main = printInt (consume 0)
```

```cirka
module Main
trait Dflt t where
  dflt : t
impl Dflt (List Int) where
  dflt = 0 :: Nil
firstNZ : Dflt (List ({d : Int | d /= 0})) => List ({d : Int | d /= 0})
firstNZ = dflt
main : IO ()
main = case firstNZ of
  Nil => printInt 1
  (d :: _) => printInt (divNZ 10 d)
```

```sh
cirka check Main.cirka                   # どちらも診断なしに通る
cirka run --contracts=check Main.cirka   # どちらも 0 で除算する
```

(FEAT-0307 Phase 1-4 の 677ccba で確かめた。)

## 期待される動作

インスタンスの照合で洗練を比べる。洗練のない目標に洗練された実装を選ばず、洗練された目標を洗練のない実装で解くのは、
トレイトのメソッドが型の値を作らない (`Eq`・`Ord`・`Show` のように受け取るだけの) 場合に限る。案:

- 当面: 実装の頭と、型に書いた制約の引数に、洗練型 (別名で書いたものも) を書くことを、位置付きの診断で拒む。
- 本来: インスタンスの照合 (`match_val`・`effect_rel`・`head_key`・`overlaps`) で、whnf の前に洗練の層
  (`Ev::refinement`) を比べる。両側に洗練があれば基の型と述語を比べ、片側だけなら一致しないとする (照合の変数は除く)。
  BUG-0081 の「基の型だけを取るメタ変数」(メタ変数を通る目標は洗練を持たなくなる) と合わせて設計する。単に厳密にすると、
  洗練された値を受け取るだけのメソッド (`show`) の目標が解けなくなるので、トレイトが型の値を作るかどうかで分ける必要がある
  (§9.1 の未決事項 28)。

## 原因

`{x : A | p}` は `A` に簡約される型 `subsetOf A p` (spec-v0.0.4.md §3) で、インスタンスの解決は照合の前に型を whnf する:

- `search` (`crates/cirkalang-elab/src/elab/traits.rs`) が目標の引数をすべて whnf する。
- `head_key`・`impl_key` は whnf した頭で目標と実装を引き、`match_val` は照合の各段で両側を whnf する。`effect_rel` も同じ。
- whnf は `subsetOf A p` を `A` にする (`eval.rs` の `prim_reduce`、`(Prim::Subset, 2) => args[0]`)。
- `impl_sig` は実装の頭の洗練を拒まない。

検査器 (`cirkalang-check`) は印 (`primRefine`) からしか義務を作らず、実装が分かっているメソッドの呼び出しは呼び出しとして
記録するだけ (`walk.rs`)。推敲器はメソッドの仮引数の型を `Int` と見るので、呼び出す所に印を付けない。

## 修正

- [x] 回帰テストを追加 (上の 2 つと `Has` のもの。legacy と v2、`verify`・`check`・`off`)
- [x] 修正

FEAT-0307 Phase 1-4 の決定のとおり、v0.1.0 では洗練をインスタンスの解決に関わらせない (上の「当面」の案): インスタンス
(効果の handler を含む) を選ぶ型に洗練があれば、位置付きの E1263 にする。直接書いたもの・型の別名 (別名の別名も) で書いた
もの・引数の中のもの (`List {d : Int | d /= 0}`) のどれも同じ。洗練の層でインスタンスを照合すること (上の「本来」の案。
トレイトが型の値を作るかどうかで分ける) は v0.1.X に送る (`spec-v0.1.0.md` の対象外)。

### 規則

`crates/cirkalang-elab/src/elab/refined_instances.rs`:

- 宣言の所: インスタンスを選ぶ型を記録し (`record_instance_type`、`InstanceType`)、推敲の最後に調べる
  (`check_instance_types`。`run` の終わり)。小文字の名前の型の別名 (legacy の `nz : Type`、v2 の `fn nz() -> Type`) の本体は
  関数の本体と一緒に推敲されるので、それより前には中身が分からない。トレイトの引数のどれかに洗練があれば
  (`Ev::refined_anywhere`。引数として渡した型の関数の本体の洗練も含む: `Dflt (Wrap nzOf)`、BUG-0081 の規則) E1263。
  `Send` の制約は調べない (インスタンスで選ばず、メソッドもない。BUG-0081 の逸脱と同じ理由)。報告はソースの順で、同じ
  位置の同じ種類のものは 1 回 (洗練された構築子の型は 2 回推敲される)。各型は項目 1 つ分の燃料で調べ、尽きれば E1220
  (Unit S2 のレビュー。前は最後に推敲した本体の残りの燃料で調べ、尽きると洗練のない型として診断なしに通した)。
  - `impl` の頭 (`InstanceSite::ImplHead`) と制約 (`ImplContext`): `traits.rs` の `impl_sig`。
  - 型に書いた制約 (`Constraint`。`C t =>`・`[C t]`・`Has e es`): `infer` の Π の所 (定義域がトレイトの暗黙の束縛子)。
  - スーパートレイト (`Supertrait`): `traits.rs` の `trait_item`。
  - ラベルは洗練を書いた所 (`{x : A | p}`、または洗練を与える別名の使用。`gives_refinement`)。なければ型全体。
  - 型の別名は `impl` の頭とスーパートレイトにはもともと書けない (E1121。型が分かる前に推敲される)。そこでは洗練は直接
    書いたものだけ。スーパートレイトの洗練の述語には関数もトレイトのメソッドも使えない (E1121)。述語が推敲できなかった型
    (中に誤りがあるもの) には E1263 を重ねない (`has_error`)。
- 使う所: インスタンスの探索の目標 (`try_solve` の `Goal::Instance`、`check_int` の `Num` の目標) の引数に洗練があり、
  探索が基の型の実装を見つけたら、E1263 にして `Term::Error` を入れる (`refined_goal`)。実装のない目標は今までどおり
  満たされない目標 (E1253)、整数リテラルなら型の不一致 (E1200) (Unit S2 のレビュー。前は探索の前に E1263 にしたので、
  `xs : List nz; xs = 5` の案内 `use List Int` に従っても通らなかった)。制約の型のメタ変数は基の型だけを取る (BUG-0081)
  ので、ここに来るのは、明示の引数で渡した型 (`useAt : (t : Type) -> (x : t) -> Consume t => Int` の
  `useAt ({d : Int | d /= 0}) 5`)、制約より前の明示の引数で解けたメタ変数 (`late : (x : a) -> Consume a => Int` の
  `late ys`、`ys : List nz`)、引数の中に洗練がある型で使った整数リテラル (`b : Box nz; b = 5` の `Num (Box nz)`) だけ。
  暗黙の引数だけを入れた大域 (関数・構築子・トレイトのメソッド) の型の、その位置の制約に洗練が書いてあれば、宣言の所で
  報告するので使う所では繰り返さない (`refined_param`、`Pending::written`。大域の型の束縛子を数えて調べる。Unit S2 の
  レビュー。前は関数の型注釈に書いた制約しか知らず、メソッドの型の制約は使う所ごとに重ねて報告した)。使う所の案内は、
  代わりに使う型 (洗練をすべて落とした型) を示す。
- 探索 (`search`・`head_key`・`impl_key`・`match_val`・`effect_rel`・`overlaps`) は変えていない: 実装の頭・書いた制約・目標の
  どれにも洗練が残らないので、基の型だけを比べてよい。`Drop`・`Release` の探索 (`raii.rs`・`can_weaken` が `search` を直接
  呼ぶ) は値を受け取るだけなので、今までどおり。

### 診断

E1263 (新しい診断。`fail/refine/refined_instances{,_v2}.stderr` から)。legacy:

```text
error[E1263]: a refined type cannot choose an instance
  --> tests/cirkalang/fail/refine/refined_instances.cirka:32:14
   |
32 | impl Consume ({d : Int | d /= 0}) where
   |              ^^^^^^^^^^^^^^^^^^^^ a refinement in the head of an `impl`
   = note: instances are chosen by base types: the refinement `{d : Int | d /= 0}` would not be checked
   = help: write the base type `Int` here, and check the refinement in the methods (with `if`, or by calling a function whose parameter has the refined type) or where the values are made
```

v2 は案内の括弧の中だけが違う (`impl` のメソッドには契約を書けない (E1008) ので、どちらも洗練を求める関数を呼ぶよう案内し、
v2 ではそれを `requires` で言う):

```text
   = help: write the base type `Int` here, and check the refinement in the methods (with `if`, or by calling a function that `requires` it) or where the values are made
```

ラベルは位置ごとに「a refinement in the head of an `impl`」「a refinement in a constraint of an `impl`」「a refinement in a
constraint」「a refinement in a `Has` constraint」「a refinement in a supertrait」。`Has` の注記と案内 (両方の構文で同じ):

```text
   = note: the handler of an effect is found by its base type: the refinement `{d : Int | d /= 0}` would not be checked
   = help: write the base type `Int` here, and check the refinement where the values of the effect are used (with `if`)
```

使う所 (両方の構文で同じ):

```text
error[E1263]: a refined type cannot choose an instance
  --> tests/cirkalang/fail/refine/refined_instances.cirka:85:14
   |
85 | useLate ys = late ys
   |              ^^^^^^^ the instance for `Consume (List nz)` is chosen here
   = note: instances are chosen by base types: the refinement `{d : Int | d /= 0}` would not be checked
   = help: use `List Int` instead of `List nz` here, and check the refinement where it is needed (with `if`)
```

洗練が関数型・ラムダ (引数として渡した型の関数)・止まった `match` の中にあって取り出せないときは、注記は型全体を示す
(Unit S2 のレビュー。`fail/refine/refined_type_functions.stderr` から):

```text
   = note: instances are chosen by base types: the refinements in `Wrap nzOf` would not be checked
```

### テスト

- `tests/cirkalang/fail/refine/refined_instances{,_v2}.cirka` (`cirkalang_type_errors`。`cirkalang_refined_instances_in_every_mode`
  で `--contracts=check`・`--contracts=off` も同じ診断): 上の 2 つ (実装の頭、制約の引数)、`Has (Reader nz)`、別名の別名の制約
  (`Dflt (List nz2)`)、引数の中 (`impl Consume (Box {…})`)、`impl` の制約、スーパートレイト、使う所 (`late ys`)。`impl` の頭の
  別名 (`impl Consume (Cell nz2)`) は E1121 のまま。`firstNZ = dflt` は BUG-0081 の注記付きの E1200 も出る (`dflt` は基の型の値)。
- `tests/cirkalang/run/v010/trait_refined_values{,_v2}.cirka`: 洗練された値を基の型の実装 (`Num Int`・`Show`・`Eq`・`Ord`・
  利用者のトレイト・`Reader Int` の handler) に渡すものは今までどおり動く。
  Unit S2 のレビューで、直接書いた `Has (Reader {d : Int | d /= 0}) es`、明示の引数で渡した型 (`useAt`)、トレイトの
  メソッドの型の制約 (`pick` は宣言の所の 1 つだけ) を足した。
- `tests/cirkalang/fail/refine/refined_type_functions{,_v2}.cirka` (全モード): `Wrap nzOf` で `dflt` が E1200、リテラル
  `0` (`impl Num (Wrap f)`) と制約 `Dflt (Wrap nzOf)` が E1263 (前は `verify` でも `check` でも 0 で除算した)。
- `tests/cirkalang/fail/refine/refined_literal_types{,_v2}.cirka` (全モード): `Box nz` のリテラルは E1263、`List nz` と関数の
  型のリテラルは型の不一致。
- 単体テスト: `cirkalang-elab` の `refinements_do_not_choose_instances` (各位置、別名と別名の別名、使う所の案内、E1121 になる
  ものに E1263 を重ねないこと、基の型の実装で通るもの)・`refinements_in_type_functions_choose_no_instances`・
  `recursive_type_functions_are_not_refinements`・`instance_types_have_their_own_fuel`・`literal_goals_and_refinements`・
  `use_site_refinements`・`send_constraints_keep_refined_types`。

既存のテストの期待出力は、`fail/refine/refined_instances{,_v2}.stderr` が足した場合の分と BUG-0081 の注記の文だけ
変わった。

### 限界

- 洗練の層でインスタンスを照合すること (受け取るだけのトレイトで洗練を保つ) は v0.1.X に送る。それまでは、洗練された値の
  インスタンスは基の型のものが選ばれ、メソッドの結果は基の型の値 (BUG-0081)。
- 宣言の所の E1263 は推敲の最後に報告するので、同じ定義の本体の誤り (`firstNZ = dflt` の E1200) より後に出る。
- `Drop`・`Release` の目標 (RAII) は洗練を拒まない (値を受け取るだけで、洗練を仮定する値を作らない)。`Send` の制約も
  拒まない (BUG-0081 の逸脱)。
- 大域でないもの (局所の関数) を頭とする適用の制約に書いた洗練は、宣言の所と使う所の両方で報告する (使う所で抑えるのは
  大域の型の制約だけ)。

## メモ

- FEAT-0307 Phase 1-4 Unit S1 のレビュー (独立した 2 本のうちの 1 本) で見つけた。S1 の前から (S1 は `traits.rs` を整数
  リテラルの既定 (`Goal::Int`) の所しか変えていない)。S1 の修正の範囲外 (インスタンスの解決の設計の変更) なので分けた。
- BUG-0081 の修正 (制約を持つ暗黙の引数のメタ変数を基の型だけにする) は、メタ変数を通らない洗練 (実装の頭、型に書いた制約の
  引数) を塞がない。
- BUG-0121 (`impl` の変数の種の洗練を、インスタンスを使う所で示さない。FEAT-0307 Phase 1-4 の Lane D のブランチで起票)
  とは別の仕組み。
- BUG-0080 の「緩く比べるもの」の前提 (検査器の仮定する洗練はどこかで示されたか検査されたもの) は、これが直るまで成り立た
  なかった。
- Unit S2 のレビュー (独立した 2 本) の指摘で、型の関数の本体の洗練 (`Wrap nzOf`。0 で除算した)、使う所の E1263 を実装が
  見つかった目標だけにすること、宣言の所の燃料、メソッドの型の制約の重複、`Send` を直した。
