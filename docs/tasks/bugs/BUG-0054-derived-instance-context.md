# BUG-0054: 導出したインスタンスの文脈が、型のすべての引数に制約を付ける

- 状態: done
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

- [x] 回帰テストを追加 (`tests/achc/diff/derive_context.hs`、`tests/achc/fail/compile/derive_context.hs`)
- [x] 修正

## メモ

- インスタンスをすべて登録した後、辞書を作る前に、導出したインスタンスの文脈を推論する (`Tc::infer_derived_contexts`)。
  要る制約は、各構築子の各フィールドの型でのクラスの制約と、インスタンスの型でのスーパークラスの制約。これを GND の文脈の
  推論と同じ頭部正規形への簡約 (`Tc::hnf`) で型変数の制約にし、GHC の規則 (型変数だけからなり、同じ変数を 2 度含まない) を
  満たすものから、スーパークラスを通して導けるものを除き、インスタンスの変数の順に並べる (前の文脈と同じ順)。
- 再帰する型は自身のインスタンスを使うので、導出したインスタンスすべての文脈を空から始めて変わらなくなるまで繰り返す
  (`data Nest a = NilN | ConsN a (Nest [a])` の `Show [a]`、相互再帰の `Even`・`Odd`)。
- 簡約できない制約 (インスタンスがない `Show NoShow`、`Show (Succ a)`、型変数だけでない `Show (f Int)`) は文脈に入れず、
  導出したメソッドの検査が E0608 にする (前と同じ位置と文言)。
- ライブラリ (`Maybe`・`Either` など) の導出したインスタンスの文脈は前と変わらない (使わない型引数を持つ型がない)。
- GND の差分テスト `newtype_deriving_super.hs` は、導出した `Show (Tagged t)` の (Haskell 98 の) 文脈 `Show t` を GND の
  インスタンスが使う例だったので、書いたインスタンスの文脈を使う形に変えた (出力は同じ)。GHC2021 の PolyKinds では幽霊の
  型引数の種が多相になり、種 `*` の書いたインスタンスと合わないので、`newtype Tagged (t :: *)` と種を書く。
- 互換性 (scripts/compat.sh): deriving の T4528a・drvrun019 と typecheck の tcrun028 が通る (pass 120 → 123、`type` 11 → 8)。

