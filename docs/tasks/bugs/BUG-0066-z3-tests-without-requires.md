# BUG-0066: Z3 で証明する CirkaLang の実行テスト 2 つが Z3 のない環境で飛ばされずに失敗する

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0061 のホストでの確認 (Z3 のない環境で `cargo test --test cirkalang`)
- 関連: FEAT-1010, FEAT-1011

## 現象

`tests/cirkalang/run/v007/float_reduction_order` と `large_arrays` は、Z3 (`CIRKA_Z3`) のない環境で次のエラーで失敗する。
同じく Z3 で証明するほかのテスト (`sized_arrays`・`string_views`) は `skipped: z3 not found (CIRKA_Z3)` と飛ばされる。

```
error[E0501]: cannot verify the refinement `0 <= (k + 1)`
  --> tests/cirkalang/run/v007/float_reduction_order.cirka:14:28
```

## 再現手順

```sh
# Z3 のない環境で
CIRKA_TEST_FILTER=large_arrays cargo test --test cirkalang cirkalang_run -- --nocapture
```

## 期待される動作

Z3 がなければ飛ばされる (Docker のイメージには Z3 があり、CI では実行される)。

## 原因

2 つのテストの関数は `requires 0 <= k` の再帰呼び出し (`k + 1`) の証明に Z3 を使うが、ヘッダに `-- requires: z3`
(`tests/lib.rs` の `missing_requirement`) がない。

## 修正

- [x] 回帰テストを追加 (テストのヘッダの修正そのもの。Z3 のない環境で 2 つが飛ばされることを確かめた)
- [x] 修正

2 つのテストに `-- requires: z3` を付けた。

## メモ
