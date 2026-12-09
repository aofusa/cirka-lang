# BUG-0059: E0621 の型の表示で、存在型の変数が同じ名前の剛体変数と区別されない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0146 (パターンガードの型エラーテストを書く途中)
- 関連: FEAT-0140, FEAT-0146

## 現象

存在型の変数と、型シグネチャの型変数が同じ名前だと、E0621 の型が同じに見える。

```
error[E0621]: couldn't match expected type `Maybe a` with actual type `Maybe a`
 --> b59.hs:7:18
  |
7 | escape (MkT y) = Just y
  |         ----- `a` is bound by this pattern of the constructor `MkT`
```

## 再現手順

```haskell
{-# LANGUAGE ExistentialQuantification #-}
module Main where
data T = forall a. MkT a

escape :: T -> Maybe a
escape (MkT y) = Just y
main = return ()
```

`achc check` で上の E0621 になる。

## 期待される動作

GHC と同じく、存在型の変数を `a1` のように別の名前で表示する (`Maybe a` と `Maybe a1`)。型シグネチャの `a` がどこで
束縛されたかも示す。

## 原因

メッセージの名前の付け替え (`existential_renaming`) が、存在型の変数どうしの名前の重なりしか見ていない。存在型でない
剛体変数の名前を使用済みとして扱わず、付け替えた名前 (`a1`) がほかの変数の名前と重なることも確かめていない。

## 修正

- [x] 回帰テストを追加 (tests/achc/typeck/fail/exist_namesake.hs: 型シグネチャの `a` と存在型の `a`、存在型の `a` が 2 つ、
      付け替えの候補 `a1` がすでにある場合)
- [x] 修正: 存在型でない型変数の名前を使用済みにしてから、存在型の変数に名前を付ける (`a1`, `a2`, … のうち使われていないもの)。
      E0621 に、同じ名前の剛体変数がどこで束縛されたかの注記を足す (GHC と同じ)。「different existential types」の注記は、
      存在型の変数が 2 つ以上のときだけ

## メモ
