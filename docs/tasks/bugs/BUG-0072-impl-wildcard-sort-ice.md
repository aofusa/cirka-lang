# BUG-0072: `impl` の変数の種を `_` と宣言すると、型の変数が多重度 ω になる

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0305 (v2 の型変数の宣言の調査)
- 関連: FEAT-0305, FEAT-0250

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

- [ ] 回帰テストを追加 (legacy と v2 の両方。`cirkalang-elab` の `instances_do_not_take_types_at_run_time` の `_` の場合は、
      いまの E1240 を確かめているので、受け付けるように書き換える)
- [ ] 修正

案: 種が解けた後 (頭を検査した後) に `implicit` の変数の多重度を決める。FEAT-0305 で、`many` の変数に型を渡さないかの検査
(E1240) を `impl_sig` の同じ所 (頭を検査した後、解けた種で) に移したので、そこで決めればよい。「`_` なら推論した変数と同じに
扱い、多重度は 0」とすると、値の型の `{n : _}` の意味 (ω) が変わるので採らない。解けないままの種をどう扱うかも決める。

## メモ

- FEAT-0305 で v2 の `impl` の変数は `implicit`・`erased`・`many` で宣言するようになった。`erased a : _` は多重度を明示するので
  起きない (legacy の自動の束縛と同じ意味。確かめた)。`many a : _` も多重度を明示するが、種が型なら誤り: 以前は種が解ける前に
  E1240 を検査したので見逃して同じ内部エラーになり、いまは頭を検査した後に検査して宣言の所の E1240 になる
  (`fail/type/impl_many_wildcard.cirka`)。
- 宣言していない変数の案内 (E1101) は `implicit a : Type` を示すので、案内に従えば起きない。12-cirkalang.md §9.1 の設計判断 21
  は、`impl` の角括弧では `implicit x : _` ではなく `erased x : _` と書くとしている (未決事項 20 の `cirka fmt --to-v2` も同じ)。
- 種が前の変数の `implicit` (`impl[implicit k : Type, implicit a : k]`) も同じく ω になり、`k` が `Type` の所で使うと内部エラーに
  なっていた (v2 だけ。legacy の種は `impl` の変数を見ない)。こちらは FEAT-0305 で、関数の暗黙引数と同じく 0 にした。
