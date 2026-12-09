# BUG-0060: 共有フィールドの型が構築子ごとに違う Haskell 98 のレコードで Core Lint の内部エラーになる

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0146 (vanilla でない構築子のレコードの、共有フィールドの検査を書く途中)
- 関連: FEAT-0146

## 現象

複数の構築子が同じ名前のフィールドに異なる型を与えると、型エラーにならずに選択子の Core が型の合わない `case` になり、
Core Lint の内部エラーになる。

```
internal compiler error: Core Lint after desugaring: Core Lint: in `Main.b`: case alternative has type Bool, expected Int
```

## 再現手順

```haskell
module Main where
data Q = Q1 { b :: Int } | Q2 { b :: Bool }
main :: IO ()
main = print (b (Q1 3))
```

## 期待される動作

GHC と同じく型エラー (aCHC では E0603「the constructors `Q1` and `Q2` give different types for the field `b`」)。

## 原因

FEAT-0146 で入れた共有フィールドの検査 (`check_shared_fields`) は、vanilla でない構築子を含む組だけを見る。vanilla の
構築子どうしは従来の経路で、そこでは型の食い違いを検査していなかった (この版より前から)。

## 修正

- [x] 回帰テストを追加 (tests/achc/typeck/fail/record_field_types.hs: 型の違う共有フィールドは E0603、型シノニムと正格性の
      違いだけなら受け付ける)
- [x] 修正: 共有フィールドの検査を Haskell 98 の構築子どうしにも行う

## メモ
