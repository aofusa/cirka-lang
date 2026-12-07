# BUG-0052: ScopedTypeVariables でインスタンスの頭部の型変数がメソッドの本体で有効にならない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0143 の互換性の調査 (GHC のテストスイートの `programs/thurston-modular-arith` が使う)
- 関連: FEAT-0118, FEAT-0143

## 現象

GHC は `ScopedTypeVariables` のもとで、インスタンス宣言 (とクラス宣言) の頭部の型変数をメソッドの本体で有効にする。aCHC は
有効にせず、本体の型注釈の `a` は新しい型変数になって曖昧になる。

```haskell
{-# LANGUAGE ScopedTypeVariables #-}
class Named a where
  name :: a -> String

instance Named Int where
  name _ = "Int"

instance Named a => Named [a] where
  name _ = "[" ++ name (undefined :: a) ++ "]"

main = putStrLn (name [1 :: Int])     -- GHC: [Int]
```

```
error[E0609]: ambiguous type variable in the constraint `Named t3775`
```

## 再現手順

上のプログラムを `achc check` する。

## 期待される動作

GHC と同じく、頭部の型変数がメソッドの本体 (型注釈・内側のシグネチャ・`where`) で有効になる (`ScopedTypeVariables` のときだけ)。
クラス宣言の頭部の変数も、デフォルトのメソッドの本体で同じく有効になる。

## 原因

型シグネチャの明示的な `forall` の変数だけを、その定義の本体のスコープ (`Tc::scoped`) に入れていた。インスタンスのメソッドと
デフォルトのメソッドは、型検査器が作る束縛 (`extra_sigs` の型を持つ) で、頭部の変数をスコープに入れる経路がなかった。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/scoped_instance.hs`、`tests/achc/typeck/fail/instance_unscoped.hs`)
- [x] 修正

## メモ

- `ScopedTypeVariables` のあるモジュール (`Tc::scoped_modules`) では、インスタンスの頭部と文脈の型変数 (書いた名前と型の
  変数) をインスタンスごとに覚え (`inst_scoped`)、メソッドの束縛 (`extra_scoped`) の本体を調べる間スコープに入れる。クラス宣言の
  頭部の変数も、デフォルトのメソッドの束縛に同じく入れる。拡張がなければ入れない (GHC と同じ。`instance_unscoped.hs` は曖昧な
  型の誤りになる)。
- 差分テスト `scoped_instance.hs`: 式とパターンの型注釈、内側のシグネチャ (頭部の変数を汎化しない)、デフォルトのメソッド、
  関数従属で決まる文脈だけの変数。
- thurston-modular-arith はこれでインスタンスの部分は通るが、パターンの型注釈が型変数を束縛しない (BUG-0053) のと、文脈を持つ
  ランク 2 の型 (FEAT-0155) がまだ要る。

