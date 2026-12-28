# FEAT-0330: 密数値配列とカーネルの性能の計測 (Rust・C の -O3 との比較) (Phase 4 P4-1c)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0329, FEAT-1046
- 設計: [19-dense-simd.md](../../design/19-dense-simd.md)・[16-performance.md](../../design/16-performance.md)

## 概要

P4-1 のカーネルを使う CirkaLang のプログラムが、同じ算法を Rust (`-C opt-level=3`) と C (`-O3`) で素直に書いたものと同等以上に速いことを、`bench/` のマイクロベンチで確かめる。GFLOP/s と比を記録する。

## 作業内容

U7 (19-dense-simd.md §10)。

- [x] `bench/dense/` (自前の `run.sh`・`report.py`): `sgemm` (64・256・512・1024 の正方)・`q4gemv` (4096×4096・11008×4096)・`dot`・`axpy` (16・64・256・4096・1,048,576)・`softmax`・`rmsnorm` (256・4096・32000) の、CirkaLang・Rust・C の版 (同じ算法、Rust は `-C opt-level=3 -C target-cpu=x86-64-v3`、C は `-O3 -march=x86-64-v3`)
- [x] `dot` と `Q4_0` の内積は、組み込み関数 (`std::arch`) で手で書いた Rust の版との比も記録する。`sgemm` は素朴な 3 重のループの C も記録する
- [x] 短い長さ (16・64・256) の 1 回あたりの ns を記録し、呼び出しの固定費を見る。すべてスレッド 1 つ (報告に書く)
- [x] CI: 新しい制御行 `ci-dense-bench: 1` をジョブ `bench` に足す (成果物 `dense-bench`。基準は報告だけで、下回る行は報告の先頭に出す。検算の不一致・ビルドの失敗はジョブを失敗にする)。`scripts/ci-plan.py`・`tests/cross_build.rs`・`ci.yml` の説明
- [x] 正しさ: `tests/bench.rs` を `bench/dense/*/check` に広げる (インタプリタとネイティブ、漏れ 0、Rust・C と同じ検算)。`tests/ir_hashes.rs` の群に足す
- [x] 結果を 16-performance.md と 19-dense-simd.md に書く

## 受け入れ条件

- [x] `sgemm` と `Q4_0` の積で、CirkaLang の版の速さが Rust・C の `-O3` の版の 0.9 倍以上 (同じ CI の走者で計測。実行 52144046127 で満たした)
- [x] 既存のプログラムの IR と `ci-bench` が回帰しない
  - IR: `tests/ir_hashes.rs` の `ir_hashes` (`#[ignore]`、`misc` で `ci-filter: --release -- --ignored ...` を付けたときだけ動く)。`bench/dense/*/main.cirka` の群を足したので、既存のプログラムは b7cec28c と比べる。`ci-bench` は `scripts/ci-plan.py` の制御行でジョブ `bench` が動かす。
  - P1 (run 52185357536、c3eb9d1f): 既存のプログラムの IR は、b7cec28c (run 52179481018) と比べて、どの変化も Phase 4 のほかの修正の段のもの (FEAT-0328 のメモ)。`bench/dense/*/main.cirka` の 6 本は、この門で初めて IR に入った。`ci-bench` (24 本、基準 b7cec28c) は、実行時間の比の幾何平均 0.9985、命令数の比の幾何平均 0.99832、印は 0。命令数が一番動いた `session` の 2 本 (+0.83% と −4.1%) は、IR が基準と同じであることを確かめた。揺れの原因がスレッドであるというのは推定である。
  - 同じ実行の dense のベンチ: §10.3 の欄 (`mismatches`・`below_criterion`・`criterion_missing`・`half_ratio_outside`・`half_ratio_unconfirmed`) がすべて空で、§10.3 の基準を満たした。§10.4 (run 52144046127) とは CPU が違う (AMD EPYC 7763 と 9V74) ので、§10.4 からの回帰がないことの証明にはならない。BUG-0328 は開いたまま。
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - 試験: `tests/bench.rs` の `bench_programs` (`bench/dense/*/check` を MIR インタプリタとネイティブ、Rust・C の版で確かめる。`misc`、`#[ignore]` なし。Rust・C の版は、コンパイラが動かせないと飛ばし、AVX2 のない走者でも飛ばす。CI の走者は AVX2 を持つ)、`tests/cross_build.rs` の `ci_dense_bench_runs_the_bench_job` (制御行 `ci-dense-bench`、`misc`)、`tests/ir_hashes.rs` の群 (上の項)。c3eb9d1f の全体の実行 run 52178708894 で通った (その後の変更は試験と文書だけ)。

## メモ

- 2026-12-27 設計: 19-dense-simd.md §10 (ADR-369) に合わせて作業内容を詳しくした。受け入れ条件は変えない。
  区画に分けた `sgemm` は素直な Rust・C に勝ちやすいので、組み込み関数の版との比も記録する (門にはしない)。
- 2026-12-27 レビュー: `ci-dense-bench` は報告だけにした (19-dense-simd.md §10.3)。受け入れ条件の 0.9 倍は、記録した計測で判断する。
- 2026-12-27 U7a: `bench/dense/` の 6 つの計測 (`main.cirka`・`rust/`・`c/`・`args`・`check`、`sgemm/naive/`・`q4gemv/rust-intrin/`・`dot/rust-intrin/`)、`common/` (Rust と C)、`run.sh`・`report.py`、`tests/bench.rs` (`bench/dense/*/check` をインタプリタとネイティブ、Rust・C で確かめる。`CIRKA_BLESS=1` で書き換える) と `tests/ir_hashes.rs` の群を足した。細部は 19-dense-simd.md §10.3 の「U7a で決めた細部」。
  条件: どの版もスレッド 1 つ (`run.sh` は `taskset -c` で 1 つのプロセッサに固定)、Rust と C は同じ命令セット (x86-64-v3: AVX2 と FMA)。計る回でも各版が検算を出し、`run.sh` は同じ大きさの全版で一致することを確かめる (不一致・ビルドの失敗・道具の誤りだけが失敗。遅い行は失敗にしない)。報告には CPU の型・`kernelPath`・回数・5 回の中央値と最小・最大を書く。
  `sgemm` と `q4gemv` の `check` は CI の bless で作る (残りの 4 つは手で導いた)。CI の制御行と計測の記録は U7b。
- 2026-12-27: レビューの指摘で `sgemm` の検算の大きさを 20・260 から 23・263 に変えた。20 と 260 は入力の周期 5 の倍数なので積の全要素が 0 になり、`gemm` が何も書かなくても通っていた。期待値 (`sum=12766`・`sum=341566`) は、レビューと親の 2 つの Python の再計算が一致したので手で書いた。
- 2026-12-27 U7b: レビューの指摘で計り方を直した。(1) 検算は時計が止まってから計算する (全版。CirkaLang は検算を関数として返し、`timed` が 2 回目の時計の値を渡して呼ぶ)。(2) 行に `t_half=<ns か none>` を足し、`report.py` は `t_med / t_half` が 1.6〜2.4 の外の行を先頭近くに並べる (報告だけ)。`run.sh` は CirkaLang の -O2 の LLVM IR を `ir/` に書く (成果物 `dense-bench`)。(3) FMA の差 (rustc は `a * b + c` をまとめない) を `report.md` の条件と §10.3 に書いた。(4) 制御行 `ci-dense-bench: 1` とジョブ `bench` の手順・試験 (`ci_dense_bench_runs_the_bench_job`)。計測の結果は未記録 (CI の実行の後)。
- 2026-12-27 U7 の結果: CI の実行 52144046127 (`ci-dense-bench: 1`、68b9c4ed、AMD EPYC 7763、スレッド 1 つ) で、基準の行はすべて 0.9 以上 (`sgemm` 256・512・1024 は対 Rust 1.967・1.973・2.004、対 C 1.013・0.997・1.022。`q4gemv` の 2 つの大きさは対 Rust 4.817・4.824、対 C 5.810・5.797)。0.85〜0.95 の行はなく、2 回目の計測は要らない。表は 19-dense-simd.md §10.4、要約は 16-performance.md §4.2。
  §7.5 の速い経路 (`vpmaddubsw`) は入れない (`q4gemv` が基準を下回らず、組み込み関数の Rust の版とも 0.990・0.989)。
  基準の外では `dot`・`axpy` の短い長さ (固定の費用) と `rmsnorm` の 256・4096 が 0.9 を下回る。`rmsnorm` 256 は固定の費用では説明できず、BUG-0328 に起票した (Phase 4 の統合の条件にはしない)。
  未チェックの 2 つ (既存のプログラムの IR と `ci-bench` の非回帰、`scripts/ci.sh`) は、Phase 4 の統合と全体の実行で確かめる。
