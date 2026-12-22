# BUG-0072: `impl` の変数の種を `_` と宣言すると、型の変数が多重度 ω になる

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0305 (v2 の型変数の宣言の調査)
- 関連: FEAT-0305, FEAT-0250, FEAT-0307

## 現象

`impl` の変数の種を `_` (推論させる) と宣言し、その種が型 (`Type` など) になると、変数が多重度 ω (実行時に渡す) になる。
インスタンスを使う所が型を実行時の値として渡すことになり、プログラムが通らない。legacy の構文 (`impl {a : _} ->`) と v2 の
構文 (`impl[implicit a : _, …]`) の両方で起きる (以前から)。種を `Type` と書けば通る。

以前は型検査を通った後、Core への変換の後の Core Lint で内部エラーになった:

```text
internal compiler error: Core Lint after lowering: Core Lint: in `Main.main`: unknown global `Prelude.Int`
  = note: this is a bug in the compiler; please report it with the input program
```

FEAT-0305 のレビューの修正で、インスタンスを使う所が型を実行時に渡すことになれば E1240 にする検査を加えたので、いまは
内部エラーではなく使う所の E1240 になる (プログラムを受け付けるべきなのは変わらない):

```text
error[E1240]: a type is passed at runtime by the instance for `Show (Box Int)`
  = note: the implementation takes `a` at run time, and here `a` is the type `Int`; types do not exist at runtime
  = help: write the sort of `a` in the `impl` instead of `_`
```

## 再現手順

```cirka
module Main

data Box a = MkBox a

impl {a : _} -> Show a => Show (Box a) where
  show b = case b of
    MkBox x => show x

main : IO ()
main = putStrLn (show (MkBox 1))
```

```sh
cirka check Main.cirka
```

v2 の構文では `impl[implicit a : _, Show a] Show (Box a) { fn show(b) { match b { MkBox x => show x; } } }`
(`cirka check --syntax=v2`)。

## 期待される動作

`impl {a : _}` は種を推論し、種なら多重度 0 で消去する (自動で束縛した変数・`deriving` が宣言する変数と同じ)。値の型
(`impl {n : _} -> … (CArray n a)` で `n : Int`) なら従来どおり ω。

## 原因

`cirkalang-elab` の `impl_sig` (`elab/traits.rs`) は、宣言した種が種 (`Type` など) でなければ変数を実行時に渡す (多重度 ω。
spec-v0.0.6.md §1.2 の `impl {n : Int} ->`)。`_` の種はその時点で解けていないメタ変数なので `is_sort` が偽になり、型の変数
`a` が多重度 ω になる。インスタンスを使う所 (`main`) が `a` に `Int` (型) を実行時の値として渡す。

## 修正

- [x] 回帰テストを追加 (legacy と v2 の両方。`cirkalang-elab` の `instances_do_not_take_types_at_run_time` の `_` の場合は、
      いまの E1240 を確かめているので、受け付けるように書き換える)
- [x] 修正

案: 種が解けた後 (頭を検査した後) に `implicit` の変数の多重度を決める。FEAT-0305 で、`many` の変数に型を渡さないかの検査
(E1240) を `impl_sig` の同じ所 (頭を検査した後、解けた種で) に移したので、そこで決めればよい。「`_` なら推論した変数と同じに
扱い、多重度は 0」とすると、値の型の `{n : _}` の意味 (ω) が変わるので採らない。解けないままの種をどう扱うかも決める。

FEAT-0307 (Phase 1-4、Lane D) で、§9.1 の未決事項 19 の確定 (FEAT-0307 のメモ「項目 2: 未決事項 19・8 (Lane D)」) とあわせて
直した。

- 多重度の決め方 (`impl_sig`、`crates/cirkalang-elab/src/elab/traits.rs`): 多重度を宣言していない変数 (legacy の
  `impl {n : K} ->`。v2 のモジュールの変数には名前解決が多重度を与える: `implicit` は 0、`erased` は 0、`many` は ω) は、頭と
  文脈を検査するまで仮に 0 にする (頭と文脈は型として検査するので、変数の多重度を見ない)。頭を検査した後、解けた種で決める:
  種 (`Type`・`LType`・それで終わる関数の種)、前の変数 (その変数が `Type` なら型)、まだ解けないメタ変数なら 0、値の型なら ω。
  種を書いた変数 (`{n : Int}`) の結果は以前と同じ。種がまだ解けなければ、従来どおり `zonk` が E1210 にする。
  (決める時点は、レビューで定義のメタ変数を解き終えた後に改めた。下の段落。)
- 頭が型に解く `_` は 0 になるので、インスタンスを使う所が型を実行時に渡すことはなくなった。値の型に解く `_`
  (`impl {n : _} -> Width (Tagged n a)` で `n : Int`) は従来どおり ω で、メソッドが使える。
- 使われなくなったものを除いた: E1240 の案内「write the sort of `a` in the `impl` instead of `_`」と、それを選ぶために
  `runtime_type_arg` が辿っていた宣言の種 (戻り値の 3 つ目)。
- v2 の `impl[implicit a : _, …]` は、未決事項 19 の確定 (B1) で `implicit` が種によらず 0 になったので起きない。
  値を実行時に渡す変数は `many n : _` と書く (頭が型に解けば、従来どおり宣言の所の E1240)。

回帰テスト:

- `crates/cirkalang-elab/src/tests.rs`: `legacy_impl_variables_take_their_multiplicities_from_their_sorts` (新規。legacy の
  辞書の多重度: `{a : _} -> {n : Nat}`・`{a : Type} -> {n : _}`・`{n : _}` と頭が束縛する変数・前の変数に解く `{a : _}`・
  `Type -> Type` に解く `{f : _}`)、`impl_variables_take_their_declared_multiplicities` (v2 の `implicit a : _`・
  `many n : _`)、`instances_do_not_take_types_at_run_time` (`_` の場合を、E1240 ではなく受け付けるように書き換えた。
  legacy も)。
- `tests/cirkalang/run/v010/impl_wildcard_sort.cirka` (legacy) と `impl_wildcard_sort_v2.cirka` (v2): 上の再現手順の
  `Box`、値の型に解く `_` をメソッドが使う `Tagged`、頭が束縛した変数を消去する関数が使うインスタンス、前の変数に解く `_` を
  `P Type Int` と `P Nat (S Z)` で使う所。`cirkalang_fmt_to_v2_conversions` も legacy の版を変換して同じ出力を確かめる。

FEAT-0307 のレビュー (Unit D1) で見つけた残り: 種がリテラルの既定でしか解けない `_` (`impl {n : _} -> Val (n = 3)` の
`3` の `Int`) は、頭を検査した時点ではまだメタ変数なので 0 になり、上の「値の型なら ω」に反していた。メソッドが `n` を
使うと E0304 で、案内は書いたとおりの `impl {n : _} -> …` を勧めていた。多重度は、定義のメタ変数を解き終えた後
(`solve_pending(true)`。リテラルの既定もここで決まる) に決めるようにした。E0304 の案内の種は、`_` と書いたなら解けた種を
示す (v2 の `impl[implicit n : _]` は「declare it `many n : Int` in the `impl` …」)。回帰テスト:
`legacy_impl_variables_take_their_multiplicities_from_their_sorts` (`{n : _}` と頭 `Q n 3`)、
`erased_impl_variables_used_at_run_time_suggest_many` (v2 の `implicit n : _`)、`run/v010/impl_wildcard_sort` (`Val (n = 3)`。
3 を出力する)、`fail/type/impl_wildcard_sort_help` (v2、案内)。

## メモ

- FEAT-0305 で v2 の `impl` の変数は `implicit`・`erased`・`many` で宣言するようになった。`erased a : _` は多重度を明示するので
  起きない (legacy の自動の束縛と同じ意味。確かめた)。`many a : _` も多重度を明示するが、種が型なら誤り: 以前は種が解ける前に
  E1240 を検査したので見逃して同じ内部エラーになり、いまは頭を検査した後に検査して宣言の所の E1240 になる
  (`fail/type/impl_many_wildcard.cirka`)。
- 宣言していない変数の案内 (E1101) は `implicit a : Type` を示すので、案内に従えば起きない。12-cirkalang.md §9.1 の設計判断 21
  は、`impl` の角括弧では `implicit x : _` ではなく `erased x : _` と書くとしている (未決事項 20 の `cirka fmt --to-v2` も同じ)。
- 種が前の変数の `implicit` (`impl[implicit k : Type, implicit a : k]`) も同じく ω になり、`k` が `Type` の所で使うと内部エラーに
  なっていた (v2 だけ。legacy の種は `impl` の変数を見ない)。こちらは FEAT-0305 で、関数の暗黙引数と同じく 0 にした。
