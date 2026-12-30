# BUG-0345: `callback_struct_args_late` のリリースのランタイムで、残るオブジェクトが時々 1 つ多い

- 状態: todo
- 重大度: major
- 発見箇所: BUG-0344 の全体の実行 52801091331 (881959d3) の `test (cirkalang-run)`。`tests/cirkalang/run/v010/callback_struct_args_late.cirka`
- 関連: BUG-0342, BUG-0344

## 現象

`cirkalang_run` の 1 件だけが落ちた (`[cirkalang-run] 250 passed, 1 failed, 0 skipped`)。

```
=== FAIL callback_struct_args_late
[release] allocs/frees Some((131, 128)): expected 2 objects left, as on the debug runtime
```

- このテストは `skip-backend: interp` なので、インタプリタとは比べない。
- `tests/lib.rs` の `check_native` は、デバッグのランタイムで残った数 (CAF が持つもの。そのリークの検査は通っている) を基準にする。ほかのランタイムでは、残る数がそれと同じであることを求める。
- この実行では、デバッグのランタイムで 2 つ残り、リリースのランタイムで 3 つ残った (131 − 128)。

同じコンパイラのコードで、前の実行は通っている。

- BUG-0344 の実行 52788187538 (d18c1766) の cirkalang-run は `251 passed, 0 failed, 0 skipped` だった。
- d18c1766 と 881959d3 の違いは、`crates/cirka-core/src/tests.rs` と `crates/cirka-mir/src/guard_tests.rs` の 2 つの単体テストのファイルだけである (`git diff --stat d18c1766 881959d3`)。
- main の全体の実行 52746090960 と 52785849660 でも、cirkalang-run は `251 passed, 0 failed, 0 skipped` だった。

なので、時機によって起きる失敗とみる。生成コードの違いが原因ではない。

## 再現手順

まだ再現していない。CI で `ci-cases: v010/callback_struct_args_late.cirka` を何回も流し、落ちる割合を数える。

## 期待される動作

どのランタイムでも、残るオブジェクトの数はデバッグのランタイムと同じになる (CAF が持つものだけ)。

## 原因

未調査。プログラムの流れは次のとおり。

1. 輸出 `bug0342_keep` は、C から主スレッドで呼ばれる。
   - スレッド `t` を `spawn` で始める。`t` は、C が `scrubbed` を 1 にするまで `yield` で待ち、`s` と `l` を表示する。
   - `t` を閉じ込めた `mkJoiner` の関数ポインタを返す。
2. 主スレッドは、その関数ポインタを `"dynamic"` で呼ぶ。中の `join t` が、`t` が終わるのを待つ。
3. 主スレッドは `freeFunPtr` で関数ポインタを放し、終わる。

時機で変わりうるところ (仮説):

- (a) **スレッドの終わりと終了時の検査の間。**
  - `thread_main` は、`FINISHING` を増やしてから結果を置く (`finish_thread`)。そのあとで、ハンドルを放し、統計を合計に足し (`alloc::thread_exit`)、最後に `FINISHING` を減らす。
  - 終了時の `finish` は `wait_finishing` で `FINISHING` が 0 になるのを待つ。なので、この順では漏れないはずである。
  - `"dynamic"` の呼び出しと `"wrapper"` の handler を通る道で、この順が崩れないかを確かめる。
- (b) **参照数の競合。** 2 つのスレッドから参照を減らすオブジェクトが共有の印を持っていないと、減算が失われ、1 つ残りうる。安全性に関わるので、こちらを先に調べる。
  - 候補は、`t` のハンドル、`mkJoiner` の閉包、`t` の閉包が閉じ込めた構造体の値。
- (c) **CAF の評価の競合。** 2 つのスレッドが同じ CAF を同時に評価すると、負けた側の値が残りうる。
  - ただし `t` が表示する間、主スレッドは `join` で止まっている。なので可能性は低い。

## 修正

- [ ] 落ちる割合を CI で数える (同じテストを何回も流す)
- [ ] 残った 1 つが何かを突き止める (リリースのランタイムの残りの内訳。TSan の構成でこのテストを流す)
- [ ] 原因に応じて、ランタイムを直す (参照数の競合なら)、またはテストの比べ方を直す
- [ ] 回帰テストを追加 (時機を固定して、同じ道を必ず通るもの)

## メモ

- 2026-12-30: 実行 52801091331 で発見。数え方は、ジョブ `test (cirkalang-run)` のログにある `=== FAIL` の行と、各実行の `[cirkalang-run]` の行。BUG-0344 の統合の木 (3e75301b) の全体の実行も、このテストを流す。
- 2026-12-30: 時機を固定した 2 本を追加した (`tests/cirkalang/run/v010/`)。元のテストと `callback_struct_args_late_yield` / `_noyield` に `-- tsan: 1` を付けた。TSan のデータ競合の有無と、残る数の不一致は分けて読む。
  - `callback_struct_args_late_yield`: スレッド `t` の最初の `bug0345y_scrubbed` が呼ばれるまで C が待ってから上書きする。`waitScrubbed` は必ず 1 回以上 `yield` する。
  - `callback_struct_args_late_noyield`: `bug0345n_scrubbed` が C の中で `scrubbed` が 1 になるまで回る。`waitScrubbed` の最初の確認で 1 が見えて、`t` は `yield` しない。
  - どちらも sleep は使わず、C の握手だけで順序が決まる。
