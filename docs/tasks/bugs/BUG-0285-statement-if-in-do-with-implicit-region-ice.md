# BUG-0285: `if` を文として置いた `do` ブロックで、暗黙のリージョンを持つ関数を呼ぶと ICE になる

- 状態: in-progress
- 重大度: major
- 発見箇所: tests/cirkalang/run/v010/vulkan_async.cirka (FEAT-0331、c46dd972 の CI)
- 関連: FEAT-0331

## 現象

`do` ブロックの途中に `if (...) { f ... } else { g ... };` を文として書き、分岐が暗黙の引数 (`[implicit s : _]`、リージョン) を持つ関数の呼び出しだと、コンパイラが内部エラーで止まる。

```
internal compiler error: TT Lint: in Main.overlap: error term in an elaborated program
... expected a type, found a term of type <error>
... type mismatch: expected (erased _ : Type) -> Type, found <error> -> Type
```

同じファイルの `pollEnd` (`[implicit s : _]` を持ち、`if` が `do` ブロックの最後の式) は通る。`if` が最後の式のときは、期待する型が分かっている。

## 再現手順

`tests/cirkalang/run/v010/vulkan_async.cirka` の `overlap` の、`if (firstFirst) { waitBoth g s1 s2 } else { waitBoth g s2 s1 };` (`s1`・`s2` は `Vk.submit` の結果の `Pending s`、`waitBoth` は `[implicit s : _]` を持つ `VkIO s ()` の関数) を使う版 (c46dd972 の `overlap`):

```
fn overlap[implicit s : _](g : Vk.Gpu s, p : Vk.Pipeline s, firstFirst : Bool) -> Vk.VkIO s Bool do {
  let n = 1000;
  ...
  s1 <- Vk.submit g (...);
  s2 <- Vk.submit g (...);
  if (firstFirst) { waitBoth g s1 s2 } else { waitBoth g s2 s1 };
  r1 <- Vk.read b1;
  ...
}
```

## 期待される動作

`if` を文に置いても、ふつうの関数呼び出しの文と同じに型検査される (または、診断が出る。ICE ではない)。

## 原因

未調査 (crates/ は P4-2 の範囲外)。`cirkalang-elab` の読み取りからの推測: `VkIO s` は `IO` ではないので、`e; rest` は `e >>= \_ => rest` に開かれ (`elab.rs` の `Stmt::Expr`)、`e` は期待する型を持たずに (`?m ?a` の形のメタ変数に向けて) 推論される。`if` の 2 つの分岐は、暗黙の `s` を取る関数の呼び出しで、`s` が決まる前に `?m` へ合わせようとして <error> が入り、Core に残るのではないか。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

回避: `if` を `[implicit s : _]` を持つ別の関数に包んで、文として呼ぶ (`waitInOrder g firstFirst s1 s2;`)。`let n = 1000;` は原因ではない (`polling` にも同じ形がある)。
