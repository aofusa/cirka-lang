# BUG-0057: 種の誤りを診断せず、Core Lint の内部エラーになる

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0142 (種の扱いの調査)
- 関連: FEAT-0103, FEAT-0118, FEAT-0143

## 現象

型検査器が種を検査しないので、種の誤った型が Core まで進み、Core Lint の内部エラー (ICE) になる。ユーザーの誤りで
内部エラーを出してはならない (AGENTS.md §8)。

```haskell
f :: Maybe Maybe -> Int
f _ = 1

g :: Int Bool -> Int
g _ = 2

data P f = P (f Int)

h :: P Int -> Int
h _ = 3
```

```
internal compiler error: Core Lint after desugaring: Core Lint: in `Main.f`: type argument `Cirka.Base.Maybe` of `Cirka.Base.Maybe` has kind (-> Type Type), expected Type
internal compiler error: Core Lint after desugaring: Core Lint: in `Main.g`: `Int` takes 0 type arguments, got 1
internal compiler error: Core Lint after desugaring: Core Lint: in `Main.h`: type argument `Int` of `Main.P` has kind Type, expected (-> Type Type)
```

正しいプログラムでも、表現の種を適用の引数の数から推すので、引数に高階の型構築子を取る引数の種を誤る
(`data T f = T (f Maybe)` の `f` を `Type -> Type` とし、`T G` が Core Lint の内部エラーになる)。

## 再現手順

```sh
achc check kinds.hs
```

## 期待される動作

GHC と同じく種の誤りを型の位置付きで報告する (`Expected kind ‘Type -> Type’, but ‘Int’ has kind ‘Type’`)。

## 原因

種の推論がなく、データ型・クラスの引数の表現の種を、型の中での適用の引数の数から推している (`applied_arity`・`applied_kind`)。
型シグネチャの型の種は検査しない。

## 修正

FEAT-0142 の種の推論と検査 (14-achc-advanced.md §2.8) で直す。

- [x] 回帰テストを追加 (`tests/achc/typeck/fail/kind_errors.hs`・`kind_promoted.hs`、正しいプログラムは
      `tests/achc/diff/higher_kinds.hs`)
- [x] 修正

## メモ

- FEAT-0142 の種の推論と検査で直した。ユーザーが書いた型の種の誤りは E0630 (`expected a type, but `Maybe` has kind
  `Type -> Type``、`` `Int` is applied to too many type arguments``、`expected kind `Type -> Type`, but `Int` has kind
  `Type``)。データ型・クラス・族の引数の表現の種は推論した種を消去したものになり、`data T f = T (f Maybe)` の `f` は
  `(Type -> Type) -> Type` になる。
