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

`IO` 以外のモナドの `do` ブロックでは、文 `e; rest` は `e >>= \_ => rest` に開かれ、`e` は `>>=` の最初の引数の型 `?m ?a` に向けて検査される。`?m` はまだ解けていない。`e` が変数 (`firstFirst`) で分ける `if` や `match` だと、`elab_case` は分岐でその変数を置き換える前に、期待する型のメタ変数をその変数から独立にする (`prune_refined`、BUG-0022)。`Ev::prune_meta_var` は `?m` に付いた引数の列の全体 (`?m` の作られた文脈の変数と、そのあとの `?a`) を解の λ の引数にしていた: `?m := \x0 x1 x2 => ?m' x0 x2`。`?m` が単独で現れる所 (`>>=` の暗黙のモナドの引数) では、最後の λ (`\x2 => VkIO s x2`) が残る。メタ変数の解の λ は引数の型を持たない (`Term::Error`) ので、TT Lint が 3 つの ICE を出した。誤りの項はユーザーの誤りではなく、診断を落とした所もない。プログラムは型が合う。

暗黙の `s` は原因ではない。`Maybe` の `do` ブロックの `if (b) { Just () } else { Nothing };` でも同じになる。`if` が最後の式 (`pollEnd`) なら期待する型が分かっていて、`?m` は使われない。条件が変数でない (`if (n > 3)`) と枝刈りをしないので起きない。

## 修正

- [x] 回帰テストを追加
- [x] 修正

- `Ev::prune_meta_var` と、単一化の中の枝刈り `Ev::prune` は、解の λ を落とす引数の最後の位置までにする。そのあとの引数は `?m'` にそのまま渡す (η 簡約した形)。`?m` は作られた文脈の変数より多くの引数に適用されることがある (`?m ?a`) が、解はそれらを取らない。
- 守りとして `zonk` は、引数の型が `Term::Error` の λ (メタ変数の解) が `\x => f x` の形で残り、`f` が型の構成子 (データ型・基本型・変数を頭に持つ適用) で `x` を含まないとき、`f` に η 簡約する。`tt::unshift` (束縛を 1 つ取り除く) を足した。

## 試験

- 単体試験 `statement_match_in_a_do_block_of_a_user_monad` (cirkalang-elab、`lib/cirkalang/core` で推敲): `Tagged s` (`s` を消去する添字に持つモナド) の文の `if`・`match`・組の `match`・`x <- if`・`_ <- if`・`else if` の鎖・`do` の枝・入れ子の `do`、と `Maybe` の文の `if`。`unshift_moves_free_variables_down` (`unshift`)。
- 実行試験 `tests/cirkalang/run/v010/do_statement_match.cirka` (v2): 同じ形を両方の枝で実行する。`.stdout` は手書き (bless で確かめる)。

## 兄弟の形

| 形 | 結果 |
|----|------|
| 文の `match` (変数で分ける) | 同じ原因 (`elab_case` の変数の経路)。直った |
| 組の変数の `match` | 同じ原因 (`prune_refined` の組の経路)。直った |
| `x <- if …`・`_ <- if …` | `>>=` に開かれ同じ。直った |
| 入れ子の `do` | 内側の `>>=` で同じ。直った |
| `else if` の鎖 (BUG-0069 の `check_if`) | 内側の `if` が枝刈りされた `?m'` をさらに枝刈りする。直った |
| `do` の枝 | 枝はメタ変数の型に向けて `>>=` に開かれる。問題なし |
| 変数でない条件 (`if (n > 3)`) | 枝刈りしないので元から起きない |

ユーザーの誤りになる形はなかったので、失敗試験は足していない。

## メモ

回避: `if` を `[implicit s : _]` を持つ別の関数に包んで、文として呼ぶ (`waitInOrder g firstFirst s1 s2;`)。`let n = 1000;` は原因ではない (`polling` にも同じ形がある)。修正のあとは `vulkan_async.cirka` を元の形に戻せる (FEAT-0331 の範囲)。
