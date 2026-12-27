# BUG-0285: `if` を文として置いた `do` ブロックで、暗黙のリージョンを持つ関数を呼ぶと ICE になる

- 状態: done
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
- `zonk` の守り (メタ変数の解の λ が引数の型 `Term::Error` のまま残ったときの η 簡約) は、レビューで外した。理由: (1) 頭が引数を持つ変数だと、`\x => f a x` を `f a` にすると、`f` が実行時の関数なら `f a` を先に評価する (発散やパニックで違いが出る)。`zonk` は型を持たないので、型の構成子と関数を区別できない。(2) 枝刈りの修正のあとは、どの試験もその枝に届かない。届かない守りは、次の内部エラーを ICE ではなく黙った書き換えにしてしまう。上の兄弟の形は、どれも枝刈りの修正だけで直る: 分ける変数はメタ変数の作られた文脈の変数で、`?m` が単独で現れる所は文脈の変数をすべて渡すので、解の λ がそれより多くなることはない (`else if` で 2 度目の枝刈りをしても、渡し続けた引数で足りる)。落とす変数が文脈より後の余分な引数の位置にある場合 (または `Ev::solve` が文脈より多い引数で解く場合) は、まだ ICE になりうるが、そうなる形は見つけていない。

## 試験

- 単体試験 `statement_match_in_a_do_block_of_a_user_monad` (cirkalang-elab、`lib/cirkalang/core` で推敲): `Tagged s` (`s` を消去する添字に持つモナド) の文の `if`・`match`・組の `match`・`x <- if`・`_ <- if`・`else if` の鎖・`do` の枝・入れ子の `do`、と `Maybe` の文の `if`。
- 単体試験 `statement_if_with_branches_of_different_monads_is_a_type_error`: 文の `if` の 2 つの枝が `Tagged Int` と `Tagged Bool`、`Maybe` と `List` のとき、2 つめの枝に E1200 (位置つき) が出て、ICE にならない。
- 単体試験 `pruning_in_a_renaming_leaves_no_lambda_for_extra_arguments`: 単一化の中の枝刈り (`Ev::prune`) の側。`?m1 x0 x2 =? List (?m2 x0 x1 x2)` (`?m2` は `x0 x1` の文脈で作られ、`x2` にも適用されている) を解き、`?m2` の解を 2 つの引数で読み戻しても、λ や `<error>` が残らない。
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
- 2026-12-27: 合流の前の確かめ。a4e320c9 の全体の bless の実行 (CI run 52082185624) がすべて成功し、どのパッチも空だった
  (ハーネスの場合 3,570 件が成功、失敗 0、スキップ 20。lint の群で cargo fmt と clippy も通った。手書きの `do_statement_match.stdout` はそのまま合った)。
  IR の同一性のゲート (CI run 52089553093、基準は 1a769cb7): 既存の 802 件はすべて同じ (変化 0、削除 0)。増えたのは `do_statement_match` の 2 件だけ。
  レビューは合格。main に統合した後、feat/phase4 の `vulkan_async` の回避 (`waitInOrder`) を元の形に戻す。
