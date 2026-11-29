# BUG-0026: 型の中の多重定義された演算 (`Tagged (2 + 5) Bool`) でインスタンスの解決が ICE になる

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0250 (impl の値の変数を試したとき)
- 関連: FEAT-0250

## 現象

値を引数に取る型の引数に、多重定義された演算 (`+` など) を書いた型注釈があると、その型のインスタンスを探すときに ICE になる。

```
internal compiler error: the solution of a constraint escapes its scope: `impl$Width$0`
error[E1210]: cannot infer this implicit argument or `_`
```

リテラルだけ (`Tagged 7 Bool`) なら起きない。impl の変数の多重度 (FEAT-0250 で値の変数を実行時に渡すようにした) とは関係なく、変数を宣言しない impl でも起きる。

## 再現手順

```
data Tagged (n : Int) (a : Type) = MkTagged a

trait Width a where
  width : a -> Int

impl Width (Tagged n a) where
  width _ = 0

main : IO ()
main = print (width (MkTagged True : Tagged (2 + 5) Bool))
```

```sh
cirka run Main.cirka
```

## 期待される動作

`0` を出力する (`2 + 5` は `7` に評価されるか、解けていないメタ変数を含んだままインスタンスが選ばれる)。

## 原因

`+` はトレイトのメソッドなので、`Add Int` の辞書がまだメタ変数のうちは、`2 + 5` の値は辞書のメタ変数で止まった `case`
(`Elim::Case` を持つ neutral) になる。インスタンスの頭部の変数 `n` はこの値に束縛され、解 (`impl$Width$0 {n} {a}`) を制約の
メタ変数に代入する単一化 (`traits.rs` の `assign`) に渡る。パターン単一化の `rename` (eval.rs) は neutral の spine の
`Elim::Case` を扱わずに失敗していたので、`assign` が ICE を報告した。同じ失敗は、止まった `case` を含む解を持つメタ変数の
単一化すべてで起こりえた (通常の単一化では型の不一致に見える)。

## 修正

- [x] 回帰テストを追加 (`tests/cirkalang/run/v006/impl_value_expr.cirka`: 変数を宣言しない impl と、`{n : Int}` を実行時に
      受け取る impl の両方。`2 + 5` と `3 * 4 - 2` が実行時に 7 と 10 になる)
- [x] 修正: `rename` が止まった `case` を `quote_case` と同じ形で写す (`rename_case`)。選択肢のフィールドは順に次の変数を束縛する。
      辞書のメタ変数が後で解けると、解の中の `case` が簡約される

## メモ
