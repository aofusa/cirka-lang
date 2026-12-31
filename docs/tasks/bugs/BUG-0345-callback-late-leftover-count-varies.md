# BUG-0345: `callback_struct_args_late` のリリースのランタイムで、残るオブジェクトが時々 1 つ多い

- 状態: done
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

どのランタイムでも、残るオブジェクトはその実行が評価した CAF が持つものだけになる (`allocs − frees == caf_held`)。
評価される CAF はスレッドの進み方で変わってよい。

## 原因

**ランタイムの誤りではなく、テストの比べ方の誤り。** 評価される CAF の数がスレッドの進み方で変わるのに、ハーネスは別の
プロセス (debug の実行) の残る数を基準にしていた。

- CI の実行 52836989527 の、各実行の allocs − frees:

  | テスト | debug | release | tsan | tsan-system |
  |---|---:|---:|---:|---:|
  | `callback_struct_args_late_yield` (`t` は必ず yield する) | 3 | 3 | 3 | 3 |
  | `callback_struct_args_late_noyield` (yield しない) | 2 | 2 | 2 | 2 |
  | `callback_struct_args_late` (時機による) | 2 | 2 | 3 (失敗) | 流れず |

- TSan の 5 回の実行に報告はない。debug のリーク検査はどちらの道でも通ったので、3 つ目のオブジェクトは CAF の根から届く。
  yield の道だけが評価する CAF のものである。元のテストは、基準の debug の実行が yield しない道を、tsan の実行が yield の道を通って落ちた
  (最初の失敗 52801091331 は release の実行が yield の道を通った)。
- その CAF (IR は ir_text の実行 52845258325、Core は core_text の実行 52842028149): プログラムの CAF の根は `g.Std.Thread.yield`・
  `g.Main.waitScrubbed`・`g.Main.main` の 3 つ (IO の大域の値は MIR では CAF で、その `$init` が動作の閉包を 1 度確保する)。
  `g.Std.Thread.yield` を強制するのは、`Main.waitScrubbed` のまだ旗が 1 でない枝だけなので、yield しない道は 2 つ (main・waitScrubbed の閉包)、
  yield の道は 3 つを残す。
- 仮説 (a)〜(c) は当たらなかった: スレッドの終わりと統計の合計の順は崩れず、共有の印の漏れによる参照数の競合も、CAF の二重の評価もない
  (静的な調べと TSan の 5 回の実行)。

## 修正

- [x] 落ちる割合を CI で数える (同じテストを何回も流す)
  - CI 53010507392: 3 つのプログラム × 4 つの構成 × 300 回 = 3,600 回で、落ちたのは 0 回 (下のメモ)。
- [x] 残った 1 つが何かを突き止める (リリースのランタイムの残りの内訳。TSan の構成でこのテストを流す)
  - yield の道だけが評価する CAF `g.Std.Thread.yield` の閉包 (上の「原因」)。TSan の報告はない。
- [x] 原因に応じて、ランタイムを直す (参照数の競合なら)、またはテストの比べ方を直す
  - テストの比べ方を直した (ADR-423、10-testing.md §2)。ランタイムは統計の行に `caf_held` (終了のときに CAF の根から届く別々のヒープの
    オブジェクトの数。05-runtime.md §8) を全構成で出し、ハーネスは `interp_ok` でないプログラムの各実行で `allocs − frees == caf_held` を
    確かめる。debug の実行を基準にした比べ方はやめた。debug のランタイムは、リークがなければ歩き方の数を生きているブロックの数と比べ、
    違えば `cirka: caf_held mismatch` を出してテストを落とす。ライブラリの形は周回ごとの数なので `caf_held` を出さない (今の検査のまま)。
- [x] 回帰テストを追加 (時機を固定して、同じ道を必ず通るもの)
  - `callback_struct_args_late_yield` / `_noyield` と元のテスト (どれも `-- tsan: 1`) が、どのランタイムでも、どの時機でも通ること。
    ランタイムの単体テストに、訪れた集合 (追加・重複・拡大) と、共有と静的な節のある小さなグラフの歩き方を足した (`held::tests`)。

## メモ

- 2026-12-30: 実行 52801091331 で発見。数え方は、ジョブ `test (cirkalang-run)` のログにある `=== FAIL` の行と、各実行の `[cirkalang-run]` の行。BUG-0344 の統合の木 (3e75301b) の全体の実行も、このテストを流す。
- 2026-12-30: 時機を固定した 2 本を追加した (`tests/cirkalang/run/v010/`)。元のテストと `callback_struct_args_late_yield` / `_noyield` に `-- tsan: 1` を付けた。TSan のデータ競合の有無と、残る数の不一致は分けて読む。
  - `callback_struct_args_late_yield`: スレッド `t` の最初の `bug0345y_scrubbed` が呼ばれるまで C が待ってから上書きする。`waitScrubbed` は必ず 1 回以上 `yield` する。
  - `callback_struct_args_late_noyield`: `bug0345n_scrubbed` が C の中で `scrubbed` が 1 になるまで回る。`waitScrubbed` の最初の確認で 1 が見えて、`t` は `yield` しない。
  - どちらも sleep は使わず、C の握手だけで順序が決まる。
- 2026-12-31: 原因はテストの比べ方 (評価される CAF の数が時機で変わる)。提案 (3) が 02:32 UTC の査読で承認され、各実行の中で `allocs − frees == caf_held` を確かめる形に直した (ADR-423)。落ちる割合の計数は調整役が CI で行う。
- 2026-12-31: 単位 2 の独立のレビュー: pass-with-minors (歩き方のメモリの安全性に誤りなし。debug の `mark` と同じ辺をたどる。ハーネスはどの種類のテストでも弱くならない)。minor のうち、表の初めの大きさの上限を 2^20 に下げ、C のスレッドのコールバックの確保が合計に入らない制限を 10-testing.md に書いた。ThreadSanitizer の実行で新しい報告が出ないことは CI で確かめる。
- 2026-12-31: 単位 3: `caf_held mismatch` の行でも落ちるハーネス: tests/bench.rs (bullet-hell)、tests/selfhost.rs (3 か所)、tests/apps.rs の `leak_report`、tests/achc_compat.rs の `classify_run` (Leak)、tests/cirkalang.rs のドメイン実行、scripts/win-run-tests.ps1、scripts/mac-run-tests.sh、scripts/mac-gui-smoke.sh (判定外の報告)。tests/cross_build.rs の規則の期待を更新し、各 1 例を足した。個数を表示するだけの箇所 (tests/mir.rs、tests/core.rs、インタプリタの `r.leaked`) はそのまま。
- 2026-12-31: 単位 4: 落ちる割合の計数のテストを足した。`tests/ffi_examples.rs` の `bug0345_callback_late_repeat` (`#[ignore]`、`misc` ジョブ) が、`callback_struct_args_late{,_yield,_noyield}` を、ハーネスの構成 (debug・release、TSan が使えれば tsan・tsan-system) ごとに 1 度ビルドして 300 回 (`CIRKA_BUG0345_RUNS` で変える) 流す。各回に `check_native_linked` と同じ検査 (終了コード・`.stdout`・TSan の報告なし・`objects leaked` / `caf_held mismatch` なし・`allocs − frees == caf_held`) を `check_native_output` で当て、構成ごとに `bug0345-repeat <プログラム> <構成>: runs N, failures F, caf_held {v: 回数, …}, leftover {v: 回数, …}` の行を出す (`caf_held` と各回の `allocs − frees` の分布が、時機で本当に変わるかを示す。分布そのものは検査しない)。TSan が使えないときは `skipped tsan runs` の行で、CI の禁止のスキップの規則が実行を落とす。1 回でも落ちれば全部を挙げて失敗にする。CI の制御行 (先頭コミットのメッセージ):

  ```text
  ci-shards: misc
  ci-filter: --release -- --ignored --test-threads=1 bug0345_callback_late_repeat
  ```

  `check_native_linked` は `native_runs`・`build_native`・`native_command`・`check_native_output` に分けた (検査の中身は同じ)。未了の項目は、調整役が CI の結果で閉じる。
- 2026-12-31 (調整役、CI の結果で閉じる): **落ちる割合 = 3,600 回のうち 0 回。** CI 53010507392 (`fix/p5-b0345-rate` 7f608b34。試した木はこのコミットの木と同じ) の `test (misc)` が、上の制御行で `bug0345_callback_late_repeat` だけを流した (1 passed、ほかは filtered out)。
  - 12 行 (3 つのプログラム × debug・release・tsan・tsan-system)。どれも `runs 300, failures 0`。この実行機では TSan が使えた (`skipped tsan runs` の行はない)。
  - 分布 (`caf_held` と `leftover` は、どの構成でも各回で一致した):
    - `callback_struct_args_late`: debug・release・tsan は `{2: 300}`。tsan-system は `{2: 299, 3: 1}`。
    - `callback_struct_args_late_yield`: 4 つの構成すべてで `{3: 300}`。
    - `callback_struct_args_late_noyield`: 4 つの構成すべてで `{2: 300}`。
  - 読み: 元のテストは 1,200 回のうち 1,199 回が yield しない道 (残る 2)、1 回 (tsan-system) が yield の道 (残る 3) を通った (上の「原因」)。どちらの回も `caf_held` と一致したので、各回の `caf_held` と比べる今の比べ方 (上の「修正」の 3 つめ) では落ちない。時機を固定した 2 つは、道のとおりの値 (yield は 3、noyield は 2) だけだった。
  - テストの時間は 1,890.5 秒 (約 32 分。12 のビルドを含む)。`tests/ffi_examples.rs` の注釈の「2 to 9 minutes」は外れている。次に `tests/ffi_examples.rs` を変えるコードの単位で直す (全体の実行を流すため。この docs だけの区切りでは変えない)。
