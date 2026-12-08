# BUG-0056: 同じ解けない制約を、要求の数だけ E0608 で報告する

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0155 (文脈を持つ多相型の引数の失敗テストの作成中)
- 関連: FEAT-0110, FEAT-0155

## 現象

型シグネチャの文脈にない制約を 1 つの式で何度も要求すると、要求ごとに E0608 が出る。GHC は同じ制約をまとめて 1 度だけ
報告する (要求どうしが互いを解く)。

```haskell
f :: Show a => a -> String
f x = show (x + 1)
```

```
error[E0608]: no instance for `Num a`
 --> dup.hs:4:15        (`+`)
error[E0608]: no instance for `Num a`
 --> dup.hs:4:17        (リテラル `1`)
```

## 再現手順

```sh
achc check dup.hs
```

## 期待される動作

同じ束縛の検査で解けない、同じ制約 (ゾンクした後に等しい) は 1 度だけ報告する (最初の要求の位置)。

## 原因

`solve_sig` と `solve_top` が、解けない要求を 1 つずつ `report_unsolved` に渡している。

## 修正

- [x] 回帰テストを追加 (`tests/achc/fail/compile/unsolved_once.hs`: 型シグネチャのある束縛の `Num a` と、トップレベルの `Num Bool`)
- [x] 修正: `solve_sig`・`solve_with`・`solve_top` が、その呼び出しで報告した制約 (ゾンクした後) を覚え、同じ制約は
  最初の要求の位置で 1 度だけ報告する (`report_unsolved_once`)。GHC が要求どうしを解き合うのと同じ結果になる。

## メモ

- 既存の失敗テストの期待出力は変わらない (同じ制約を 2 度報告していたものは、どれも別の束縛の検査だった)。
