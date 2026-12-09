# BUG-0058: 型変数のない局所シグネチャの文脈で Core Lint の内部エラーになる

- 状態: todo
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

<判明したら記入>

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

FEAT-0144 の前 (FEAT-0141・FEAT-0142 の段階) のコンパイラでも起きる。
