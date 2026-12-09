# BUG-0005: パターン照合の失敗の実行時エラーが GHC の文言・位置と異なる

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0115
- 関連: FEAT-0104, FEAT-0117

## 現象

関数・`case`・ラムダのパターン照合が失敗すると、aCHC は `prog: non-exhaustive patterns` と出す。
GHC は `prog: f.hs:(3,1)-(4,10): Non-exhaustive patterns in function f` (`case` なら `... in case`、
ラムダなら `... in lambda`) のように位置と種類を出す。差分テスト (`.stderr`) で一致しない。

## 再現手順

```haskell
f :: Int -> Int
f 0 = 1

main :: IO ()
main = print (f 2)
```

```sh
achc run f.hs   # f: non-exhaustive patterns
```

## 期待される動作

GHC と同じ `f.hs:2:1-7: Non-exhaustive patterns in function f`。

GHC 9.4 (Docker の `ghc`、2026-12-09 に確かめた) の文言と位置:

| 照合 | 文言 | 位置 |
|------|------|------|
| 関数 (変数のガード付きの束縛・インスタンスのメソッド・演算子 `\|+\|`・`` `inf` `` を含む) | `Non-exhaustive patterns in function f` | すべての等式 (`where` を含む) |
| `case` | `Non-exhaustive patterns in case` | `case` の式 |
| ラムダ | `Non-exhaustive patterns in lambda` | ラムダの式 |
| `\case` | `Non-exhaustive patterns in \case` | `\case` の式 |
| 複数方向の `if` | `Non-exhaustive guards in multi-way if` | `if` の式 |
| パターン束縛 | `Non-exhaustive patterns in a : _` (GHC の `ppr`、外側の括弧と `!` を除く) | 束縛全体 |
| ガード付きのパターン束縛 | `Non-exhaustive guards in pattern binding` | 束縛全体 |
| 遅延パターン `~(Just x)` | `Non-exhaustive patterns in Just x` | それを含む照合 |

`PatternMatchFail` の文言は改行で終わり、捕まらなければ `prog: <文言>` のあとに空行が出る。

## 原因

脱糖器 (`achc-desugar` の照合のコンパイル) が失敗時に固定の文言の `Panic` を作っている。関数全体の範囲と照合の種類
(関数・case・ラムダ) を型検査器から渡しておらず、ソースマップも持っていない。レコードの実行時エラー (FEAT-0115) は
型検査器の `ghc_loc` で位置を付けているので、同じものを照合の節にも付ければよい。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/pattern_fail_texts` (44 通りの照合の失敗を GHC と比べる)・`pattern_fail_uncaught`
      (捕まらない失敗の標準エラー出力))
- [x] 修正

- 型付き AST の `Match` に失敗の文言と位置 (`tast::Fail`) を持たせ、型検査器が照合を作る所で GHC の文言を付ける。脱糖器は照合が
  失敗する所の `panic` にそれを使い、照合の位置を覚えて遅延パターン (`tast::Pat::Lazy` が GHC のパターンの文字列を持つ) の
  失敗の文言を作る。型検査器が作る失敗しない照合 (選択関数・`if` など) は今までの `non-exhaustive patterns` のまま。
- パターンの文字列は GHC の `ppr` に合わせて構造から作る (型検査器の `pat_text`)。名前とリテラルはソースのとおり、利用者の括弧は
  改名器が落とすので、部分パターンのソースの範囲の前後にある括弧の数から戻す。
- 文言は GHC と同じく改行で終わる (レコードの構築・更新の文言も)。`Cirka.Base` は改行で終わらないメッセージにだけ改行を足して
  `PatternMatchFail`・`RecConError` にし、`Non-exhaustive guards in` も `PatternMatchFail` にする。
- 設計: 14-achc-advanced.md §2.2 (パターンの失敗の文言の表)、03-type-system.md §7 (レコード)。

## メモ

- `NoMethodError` の文言 (`No instance nor default method for class operation op`) は GHC 9.4 では位置が付くかを確かめていない
  (`exc_runtime_texts` は位置のあとだけを比べる)。
- パターンの括弧の復元はソースの文字だけを見るので、左の部分パターンが括弧付きの中置パターンがタプルの最後の要素にあると
  (`(c, (a) : b)`)、余分な括弧を付ける。
