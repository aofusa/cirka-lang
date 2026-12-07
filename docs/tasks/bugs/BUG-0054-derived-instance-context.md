# BUG-0054: 導出したインスタンスの文脈が、型のすべての引数に制約を付ける

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0143 の互換性の計測 (GHC のテストスイートの typecheck/tcrun028)
- 関連: FEAT-0110, FEAT-0143

## 現象

`deriving` で導出したインスタンスの文脈は、種 `*` の型の引数のすべてにクラスの制約を付ける (`data P a = P Int deriving Show` が
`instance Show a => Show (P a)`)。GHC は構築子のフィールドの型から文脈を推論するので (Haskell 2010 §11)、使わない引数には
制約を付けない (`instance Show (P a)`)。

```haskell
data Phantom a = Phantom Int deriving (Show, Eq)
data NoShow = NoShow
main = print (Phantom 1 :: Phantom NoShow)     -- GHC: Phantom 1
```

```
error[E0608]: no instance for `Show NoShow`
```

## 再現手順

上のプログラムを `achc check` する。tcrun028 は `data PSOp a = V [String] deriving Show` の `print` で E0608 になる。

## 期待される動作

GHC と同じく、フィールドの型の制約 (`C t`) をインスタンスで頭部正規形に簡約し、型変数の制約だけを文脈にする (型変数でない
制約が残れば、GHC と同じく誤り)。

## 原因

crates/achc-typeck/src/deriving.rs の `derive_instance` が、種 `*` の引数ごとに `C a` を文脈にする (簡略化)。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

