# BUG-0058: 型変数のない局所シグネチャの文脈で Core Lint の内部エラーになる

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0144 (`tests/achc/diff/context_argument.hs` の作成中)
- 関連: FEAT-0110, FEAT-0155

## 現象

局所束縛のシグネチャが文脈を持ち、それ自身の型変数を持たない (文脈が外側のスコープの型変数だけに関する) とき、
その束縛の参照に辞書が渡されず、Core Lint の内部エラーになる。GHC は受け付ける。

```haskell
{-# LANGUAGE ScopedTypeVariables #-}
scoped :: forall a. (Show a, Num a) => a -> String
scoped x = go
  where
    go :: Show a => String
    go = show (x + 1)
```

```
internal compiler error: Core Lint after desugaring: Core Lint: in `Main.scoped`: declared type (forall (a Type)
(-> (Cirka.Base.Show a) (-> (Cirka.Base.Num a) (-> a (List Char))))) but the body has type (forall (a Type) (->
(Cirka.Base.Show a) (-> (Cirka.Base.Num a) (-> a (-> (Cirka.Base.Show a) (List Char))))))
```

## 再現手順

```sh
achc run scoped.hs   # 上のプログラムに main = putStrLn (scoped (3 :: Int)) を足したもの
```

## 期待される動作

GHC と同じく `4` を出力する (`go` の参照で `Show a` の辞書を渡す)。

## 原因

局所束縛の参照 (`let_ref`) は、型スキームが型変数を持たず、その束縛が束縛グループの再帰の表 (`rec_tvs`) にあるとき、
推論中のグループの中の再帰的な参照として `REC` の印を付けて返す (汎化のあとで、グループの型変数と辞書の引数を補う)。
型シグネチャのある束縛も `rec_tvs` に (シグネチャの型変数で) 登録するが、辞書の引数 (`rec_dicts`) は空にする。
そのため、型変数がなく文脈だけを持つシグネチャ (`go :: Show a => String`) の参照は `REC` の経路に入り、辞書の要求を作らず、
補う辞書もなかった。束縛の側は辞書の λ を持つので、Core の型が食い違った。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/local_sig_context.hs`: 外側の型変数だけの文脈を持つ局所シグネチャの参照・
      その中からの参照・再帰。GHC と比べる)
- [x] 修正 (`REC` の経路は文脈のない型スキームに限る。文脈を持つものは、ほかのシグネチャと同じく具体化して辞書を要求する)

## メモ

FEAT-0144 の前 (FEAT-0141・FEAT-0142 の段階) のコンパイラでも起きる。推論した束縛グループは、型変数がなければ文脈も
空なので、この変更の影響を受けない。
