# BUG-0072: `impl` の変数の種を `_` と宣言すると Core Lint の内部エラーになる

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0305 (v2 の型変数の宣言の調査)
- 関連: FEAT-0305, FEAT-0250

## 現象

`impl` の変数の種を `_` (推論させる) と宣言すると、型検査を通った後、Core への変換の後の Core Lint で内部エラーになる。
legacy の構文 (`impl {a : _} ->`) と v2 の構文 (`impl[implicit a : _, …]`) の両方で起きる (以前から)。種を `Type` と書けば通る。

```text
internal compiler error: Core Lint after lowering: Core Lint: in `Main.main`: unknown global `Prelude.Int`
  = note: this is a bug in the compiler; please report it with the input program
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

`impl {a : _}` は種を推論し、種なら多重度 0 で消去する (自動で束縛した変数・`deriving` が宣言する変数と同じ)。少なくとも
内部エラーにならず、型検査で受け付けるか診断する。

## 原因

`cirkalang-elab` の `impl_sig` (`elab/traits.rs`) は、宣言した種が種 (`Type` など) でなければ変数を実行時に渡す (多重度 ω。
spec-v0.0.6.md §1.2 の `impl {n : Int} ->`)。`_` の種はその時点で解けていないメタ変数なので `is_sort` が偽になり、型の変数
`a` が多重度 ω になる。インスタンスを使う所 (`main`) が `a` に `Int` (型) を実行時の値として渡し、Core に型の大域名
`Prelude.Int` が現れる。

## 修正

- [ ] 回帰テストを追加 (legacy と v2 の両方)
- [ ] 修正

案: 宣言した種が `_` なら推論した変数と同じに扱う (多重度は明示されなければ 0)。または、種が解けた後 (頭を検査した後) に
多重度を決める。

## メモ

- FEAT-0305 で v2 の `impl` の変数は `implicit`・`erased`・`many` で宣言するようになった。`erased a : _` は多重度を明示するので
  起きない (legacy の自動の束縛と同じ意味。確かめた)。宣言していない変数の案内 (E1101) は `implicit a : Type` を示すので、案内に
  従えば起きない。
