# FEAT-0329: SIMD の数値カーネル (Phase 4 P4-1b)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0328
- 設計: [19-dense-simd.md](../../design/19-dense-simd.md)

## 概要

`Std.Dense` の配列に対する基本のカーネルを、ランタイム (Rust) の中に持つ。x86_64 の AVX2・FMA と arm64 の NEON の版と、スカラーの版を用意する。x86_64 では起動時に CPU の機能を調べて選ぶ。

## 作業内容

スカラーの経路は FEAT-0328 (U1・U2) が作る。ここは SIMD の経路と振り分け (19-dense-simd.md §7、§8.4〜§8.6)。

- [x] U5 x86_64: CPU の検出 (`cpuid`・`xgetbv`、最初の呼び出しで一度だけ)・`CIRKA_DENSE_KERNELS=scalar` (`.env.sample` にも)・AVX2/FMA/F16C の版
  - [x] f32: `dot`・`axpy` (その場で書き換える、FMA なし)・`gemv`・`sgemm` (BLIS の形、6×16、KC = 256、転置を指定できる)
  - [x] 量子化: `Q4_0`・`Q8_0` の復元、活性の `Q8_0` への量子化 (スカラーとバイト単位で同じ)、内積 (GGML の `vec_dot_q4_0_q8_0`・`vec_dot_q8_0_q8_0` と同じ量。i16 に広げて `vpmaddwd`、−128 を含む任意のバイトで正確。`vpmaddubsw` の形は −128 のないブロックの速い経路だけ)
  - [x] `rmsnorm`・`softmax` (最大値を引く、自前の `exp`)・`rope` (隣り合う 2 要素を回す GGML の通常の形)・f16/bf16 の一括の変換 (F16C)
  - [x] 試験: 19-dense-simd.md §9.2 の SIMD とスカラーの比較 (一致するものはビット単位、FMA のものは §7.3 の上限、−128 を含む生のブロック)
- [x] U6 arm64: 基本の NEON の版 (`sgemm` は 8×12、量子化の内積は `vmull_s8`・`vpadalq_s16`。U5 と同じ試験、−128 を含む)。`ci-cross: macos-runtime` でコンパイルを確かめ、遠隔の Mac が使えれば実行も (`scripts/mac-run-tests.sh`)
- [x] Phase 4 のカーネルはスレッド 1 つ (複数のスレッドは後の作業)
  - 19-dense-simd.md §8.6: カーネルは呼んだスレッドだけで動き、スレッドもロックも作らない (状態は検出の結果だけ)。計測もスレッド 1 つ (§10、`bench/dense/run.sh` は `taskset -c` で固定)。設計の文でこの項は満たすので、チェックした。検出が複数のスレッドから同時でも一度だけになることは `dense::tests::the_detection_is_race_free` (`runtime` の TSan の段)。

## 受け入れ条件

- [x] SIMD の版とスカラーの版が、乱数の入力 (固定の種)・端数の長さ・揃っていない先頭で一致する (f32 の許す誤差は設計に書く)
  - `crates/cirka-runtime/src/dense/tests.rs` の群 (`runtime` の段、debug と release。入力は固定の種の `Rng`、長さは 0〜67・127・128・129・1000・4099 (`simd_lengths`)、先頭は 64 バイト境界から 0〜7 要素ずらす、端の値を含む): ビット単位は `simd_element_wise_kernels_match_the_scalar_ones`・`simd_rmsnorm_and_rope_match_the_scalar_ones`・`simd_conversions_match_the_scalar_ones`・`simd_exp_matches_the_scalar_exp`・`the_integer_f16_conversions_of_the_neon_kernels_match_the_scalar_ones` (arm64 の経路)、§7.3 の上限は `simd_dot_is_within_the_bound`・`simd_gemv_is_within_the_bound`・`simd_gemm_is_within_the_bound`、−128 を含む生のブロックは `simd_quantized_dot_is_exact_on_raw_blocks_with_minus_128`、範囲は `non_finite_inputs_stay_inside_their_ranges`。
  - どれも `#[ignore]` ではなく、AVX2 のない走者では飛ばす。CI は走者が AVX2 を持つので、`.github/workflows/ci.yml` の `runtime` の段が、群ごとに `[dense-simd] SIMD comparison ran: avx2 (<群>)` の行を求め、`skipped` の行があれば失敗にする。`the_kernels_are_simd_on_this_runner` が `kernelPath` を確かめる。AVX-512 は使わないので、AVX-512 のない走者で変わらない。f32 の許す誤差は 19-dense-simd.md §7.3。
  - 通ることは c3eb9d1f の全体の実行 run 52178708894 で確かめた (dense-simd の 8 つの群の行がすべて出た。その後の変更は試験と文書だけ)。arm64 の実行は U6 のメモ (遠隔の Mac で 35 passed)。
- [x] arm64 の版が macOS のクロスビルドで通る (実行は遠隔の Mac を使えるときだけ)
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - 試験は U5・U6 のメモのとおり (`dense/tests.rs` の SIMD の群、`cpu.rs` の値の解釈の単体)。c3eb9d1f の全体の実行 run 52178708894 で通った (その後の変更は試験と文書だけ)。

## メモ

- 2026-12-27 設計: 19-dense-simd.md (ADR-368・369) に合わせて作業内容を U5・U6 に分けた。受け入れ条件は変えない。
  許す誤差は 19-dense-simd.md §7.3 (入力から計算する γ の上限)。FMA を使うのは `dot`・`gemv`・`sgemm`・量子化の内積だけで、ほかはビット単位で一致させる。
- 2026-12-27 レビューの修正: GGML の AVX2 の内積 (`vpsignb` で符号を移して `vpmaddubsw`) は i8 の −128 で符号を誤り、i16 で飽和しうる。`fromBytes`・GGUF は任意のバイトを受け付けるので、i16 に広げる形を既定にした (19-dense-simd.md §7.5、ADR-368)。
- 2026-12-27 U5 (x86_64): `dense/cpu.rs` (検出・`CIRKA_DENSE_KERNELS`)、`dense/mod.rs` (振り分けの入口)、`dense/x86.rs` (AVX2・FMA・F16C の全カーネル)。ビット単位で一致するもの: `axpy`・`scale`・`add`・`mul`・`rope`・変換・量子化・復元・`rmsnorm`・`softmax`。§7.3 の上限で比べるもの: `dot`・量子化の内積・`gemv`・`sgemm`。−128 を含む生のブロックは正確な整数の和になる。`vpmaddubsw` の速い経路は入れていない (U7 の計測で必要なら足す)。CI の `runtime` の群は `[dense-simd] SIMD comparison ran` の行を求める。細部は 19-dense-simd.md §7.4・§7.5・§8.4・§9.5。
- 2026-12-27 U6 (arm64): `dense/neon.rs` (NEON の全カーネル)、`dense/cpu.rs` (aarch64 では検出せずに `Neon`)、`dense/mod.rs` (振り分けの aarch64 の腕)。ビット単位で一致するもの: `axpy`・`scale`・`add`・`mul`・`rope`・変換・量子化・復元・`rmsnorm`・`softmax`。§7.3 の上限で比べるもの: `dot`・量子化の内積 (`smull`・`sadalp`、−128 でも正確)・`gemv`・`sgemm` (8×12)。f16 の変換は、`fcvtn`・`fcvtl` の組み込み関数が安定でない半精度の型を使うので、整数とビットの演算にした。比べる試験は振り分けの入口を通すようにし、x86_64 と arm64 で同じコードを使う (`ran` の行は `avx2`・`neon`)。NEON の経路はクロスビルドでコンパイルを確かめただけで、遠隔の Mac ではまだ動かしていない (CI は arm64 の試験をコンパイルしない)。細部は 19-dense-simd.md §7.4・§7.5・§8.5・§9.2・§9.5。
- 2026-12-27 U6 の arm64 での実行: クロスビルドは 52128318859 (c0454040、`ci-cross: windows,macos`、runtime は debug と optimized が各 175/0/4)。遠隔の Mac (arm64、Darwin 24.5、`scripts/remote.sh mac`) で c0454040 の `cargo test -p cirka-runtime --lib -- --nocapture dense::` を debug と `--release` で動かし、どちらも 35 passed・0 failed・3 ignored だった (ignored の 3 つは、子のプロセスで走らせる試験の本体で、親の試験が通った)。SIMD の比較の 8 つの群は、すべて `[dense-simd] SIMD comparison ran: neon (<群>)` の行を出した。ログは `docs/artifacts/remote/mac/` (git の外)。
