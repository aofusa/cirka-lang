# FEAT-0328: 密数値配列 `Std.Dense` の型・所有権・記憶域 (Phase 4 P4-1a)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0327
- 設計: [19-dense-simd.md](../../design/19-dense-simd.md) (この単位で作る)

## 概要

Phase 4 (Antigravity の指示書 `phase4-instructions.md`) の P4-1 の前半。Phase 5 のゲームと Phase 6 の LLM の推論の土台として、箱に入れない連続した数値の配列を `Std.Dense` に入れる。
要素の型は `f32`・`f16`・`bf16`・`i8`・`u8`・`i32` と、ブロック単位で量子化した `Q4_0`・`Q8_0`。量子化の配置は GGML/GGUF と同じにして、Phase 6 でモデルの重みをそのまま読めるようにする。

## 作業内容

- [x] 設計 (19-dense-simd.md、ADR-366〜369): 要素の種類の表し方、所有権 (一意な配列はその場で書き換え、借用で読むときは写さない)、記憶域 (ランタイムが確保し 64 バイトに揃える)、範囲の検査、`Float`・`Int` との変換の丸め (f16・bf16 は最近接偶数)、実装の計画 (§12)
- [x] U1 `crates/cirka-kernels` (新規、`no_std`・`unsafe` なし): 種類の表・f16/bf16 の変換・Q4_0/Q8_0 の量子化と復元 (GGML と同じ)・スカラーの参照のカーネル (§7 の順序)・自前の `exp`。試験は 19-dense-simd.md §9.1 (f16 の全数・手で導いたバイト列・GGML の参照の写しとの比較)
- [x] U2 ランタイムの `DENSE` (kind 12): オブジェクトの配置と確保 (§5)・解放・`ptr_fields`・写し・入口の検査 (桁あふれを含む)・全 `cirka_dense_*` のスカラーの経路 (`cirka_dense_unique` は引数を消費する)・`cirka_rt.h`・05-runtime.md の表。試験は §9.2 のオブジェクトと検査
- [x] U3 コンパイラとインタプリタ: 最初に借用する検査の形が誤ることの再現の試験 (19-dense-simd.md §9.4)、次に消費する外部関数の表 `CONSUMING_EXTERNS` (`cirka-mir/src/lower.rs`)・prim 表 (`tt.rs`)・lowering (`Any` と `extern`、書き込みの前は `cirka_dense_unique`)・`ww.rs` の表・`raising_extern`・MIR インタプリタの `DENSE` (VM も)・`Std.Dense` の作成・読み書き・変換・バイト列・FFI。試験は §9.4・`dense_basic`・`dense_quant`・`dense_ffi`・`dense_alias` (thaw の後の元の値・2 回の thaw・lend から持ち出した値、-O0/-O2、インタプリタとネイティブ)・`fail/dense`・`dense_not_linked_when_unused`
- [x] U4 `Std.Dense` のカーネルを使わない部分: 切り出し・行列・`Made`/`Out`/`DenseError`・`lend`・`Data.Borrow` の関数。試験は `dense_slice`・`dense_thaw_failed`・`dense_thaw_out_of_range`・`fail/dense` (`f32_for_q8`・`unique_after_write`)・`tests/core/run/dense_unwind_*`
- [x] U4b カーネルの関数 (BUG-0300 のカーネルの prim とともに): 全カーネルの関数。試験は `dense_kernels` (空の行列と空の行も)・`dense_errors`・`dense_errors_fail`・`dense_kernel_order`・`dense_scalar_matches_interp`・`dense_same_array`
- [ ] 回帰の試験 (端の値: NaN・無限大・非正規化数・丸めの境目、範囲の外、長さ 0、ブロックの端数、大きさの桁あふれ)
  - 根拠 (c3eb9d1f、`#[ignore]` と `requires:` の行はどれにもない。`dense::tests` の `#[ignore]` 3 つは、子のプロセスで走る本体で、親の試験 `data_is_on_a_64_byte_boundary_with_the_system_allocator`・`an_error_ends_a_program_that_does_not_unwind`・`the_variable_pins_the_scalar_kernels` が動かす)。CI の群は、`cirka-kernels` と `cirka-mir`・`cirkalang-lower` の単体が `unit`、`cirka-runtime` の `dense::tests` が `runtime` (debug と release)、`run/v010/dense_*` と `fail/dense` が `cirkalang-run`、`tests/mir/run`・`tests/core/run` が `misc`:
  - NaN: `crates/cirka-kernels/src/tests/half.rs` の `f32_to_f16_nan_keeps_sign_and_top_payload_bits_and_is_quiet`・`f16_nan_widens_quiet_and_keeps_payload`・`f32_to_bf16_nan_is_quiet_and_keeps_the_sign`・`float_nan_is_quiet_and_keeps_sign_and_top_payload_bits`、`quant.rs` の `nan_and_infinity_inputs_do_not_panic_or_write_outside_the_block`、`kernels.rs` の `softmax_special_inputs`、`math.rs` の `exp_special_values`。ランタイムは `elements_are_read_and_written_as_their_kind` (NaN の書き込みと読み出し、バイト列を参照と比較) と `non_finite_inputs_stay_inside_their_ranges`、SIMD と同じ結果は `simd_conversions_match_the_scalar_ones`・`simd_element_wise_kernels_match_the_scalar_ones` (端の値の入力)。
  - 無限大: 上の `elements_are_read_and_written_as_their_kind` (`f64::INFINITY`)、`half.rs` の `f32_to_f16_edge_values`・`f32_to_bf16_edge_values` (65520 以上は無限大)、`quant.rs` の同じ NaN・無限大の試験、`non_finite_inputs_stay_inside_their_ranges`。
  - 非正規化数: `half.rs` の `every_f16_pattern_converts_to_f32_and_back` (65536 個すべて)・`every_bf16_pattern_converts_to_f32_and_back`・`f32_to_bf16_edge_values`・`float_rounds_directly_without_a_double_rounding`、`math.rs` の `exp_results_in_the_subnormal_range_are_rounded_once`、ランタイムの `elements_are_read_and_written_as_their_kind` (`1e-30` は f16 で非正規化数に丸まる) と SIMD の変換の比較 (`simd_conversions_match_the_scalar_ones`)。
  - 丸めの境目: `half.rs` の `f32_to_f16_matches_the_nearest_even_reference_at_the_boundaries`・`bf16_matches_the_nearest_even_reference_at_the_boundaries`・`float_rounding_agrees_with_the_f32_rounding_on_f32_values`、量子化は `quant.rs` の `round_half_away_is_roundf`・`the_first_of_two_equal_magnitudes_gives_the_scale`・`q8_0_hand_derived_bytes` (0.49999997 と 126.5 を含む)。
  - 範囲の外: ライブラリは `run/v010/dense_slice` (切り出し・行列・`tryWrite` の `OutOfBounds`)・`dense_errors`・`dense_thaw_failed`・`dense_thaw_out_of_range` (終了コード 1)・`dense_errors_fail`・`dense_errors_fail_dot`・`dense_errors_fail_gemm`・`dense_errors_fail_rmsnorm`、`tests/cirkalang.rs` の `dense_raw_write_reports_out_of_bounds` (`cirkalang-rest`)、`tests/core/run/dense_unwind_copy`・`dense_unwind_kind`、`tests/mir/run/dense_first_error` (`misc`)。ランタイムは `element_indices` (`check.rs`)、`the_first_error_follows_the_order_of_the_checks`、`an_output_overlapping_an_input_is_refused`、`the_messages_are_those_of_the_kernels`、各入口の `*_matches_the_kernels` の誤りの列。
  - 長さ 0: ランタイムの `data_is_on_a_64_byte_boundary` (長さ 0 の F32 と量子化)・SIMD の比較の長さ 0〜67 (`simd_lengths`)、`kernels.rs` の `gemm_with_an_empty_side_returns_at_once_for_any_other_size`、`check.rs` の `sizes_of_new_arrays`、`run/v010/dense_kernels` (空の行列と空の行をすべてのカーネルに) と `dense_slice` (列 0 の `row`)、`dense_slice` の `tryNew 0`。
  - ブロックの端数: ランタイムの `sizes_are_checked` (Q4_0 の 33・Q8_0 の −32 は `dense: bad length`)、`kind.rs` の `bytes_for_checks_units_and_overflow`・`elems_for_bytes_inverts_bytes_for`、`quant.rs` の `bad_shapes_are_errors_not_panics`・`quantizing_a_prefix_of_blocks_gives_the_same_bytes`、`elem.rs` の `convert_rejects_bad_pairs_and_shapes`、ライブラリは `dense_slice` の `tryNew 33 : Made Q8_0` (`BadLength`) と `tryNew 64`。
  - 大きさの桁あふれ: ランタイムの `sizes_are_checked` (2⁶²・2⁶¹ 個の F32 と `i64::MAX` 個の U8 は `dense: too large`、確保が起きず `live` が変わらない)、`kind.rs` の `bytes_for_checks_units_and_overflow`、`check.rs` の `sizes_of_new_arrays`、行列の形は `gemm_matches_the_kernels` などの桁あふれの列、ライブラリは `dense_slice` の `tryNew 4611686018427387904 : Made F32` (`TooLarge`)。
  - 試験は書き足していない。ここまでの試験が 19-dense-simd.md §9.1〜§9.2 の端の値の群で、ほかにまとめた回帰の試験は作らなかった。成功は <<FULL>> (`unit`・`runtime`・`cirkalang-run`・`cirkalang-rest`・`misc` のすべて)。

## 受け入れ条件

- [ ] すべての要素の型で、作る・読む・書く・変換の試験が通り、リーク 0
  - 要素の型 (§4.1) ごとの試験。`run/v010` の試験は `cirkalang-run` が -O0・-O2・VM・ネイティブで動かし、リーク 0 を確かめる。`requires:` の行も `#[ignore]` もない:
  - `F32`: `dense_basic` (`fromList`・`!`・`get`・`write`・`modify`・`thaw`・`toList`)、`dense_alias`・`dense_kernels`・`dense_slice`。ランタイムは `elements_are_read_and_written_as_their_kind`、`byte_strings_and_words_convert`、`c_memory_is_copied_in_and_out` (`runtime`)。
  - `F16`・`BF16`: `dense_basic` (`convert` で F32 → F16 → BF16、`size`・`elemCode`・`toList`・`byteAt`)、`dense_scalar_matches_interp` (変換のビット)。書き込みと読み出しは `elements_are_read_and_written_as_their_kind` (3 つの浮動小数点の型と NaN・無限大・−0)、`kernels` の `elem.rs` の `float_elements_round_trip_and_round_from_f64`・`convert_between_float_kinds`。ライブラリの `write` で F16・BF16 に直接書く run 試験はない (`Std.Dense` の `write` の試験は F32 だけ)。
  - `I8`・`U8`・`I32`: `dense_basic` (`fromListI` の循環 `200`→`-56`・`255`・`256`→`0`、`writeI`・`indexI`・`toListI`、`fromBytes` の U8、`elemCode`・`size`)。ランタイムは `elements_are_read_and_written_as_their_kind` の整数の表 (300→44・−129→127・263→7・−1→255・2³²+5→5・2³¹→−2³¹)、`elem.rs` の `int_elements_wrap_and_extend`・`convert_between_integers_and_f32`。`convert` で F32 から整数の型への run 試験はない (`convert_between_integers_and_f32` と `convert_matches_the_kernels` が受け持つ)。
  - `Q4_0`・`Q8_0`: `dense_quant` (`quantize`・`dequantize`・`!`・`toList`・`byteAt`・`size`・`elemCode`)、`dense_kernels`・`dense_slice`・`dense_errors` (量子化した行列と内積)、`dense_scalar_matches_interp`。読むだけなので書く試験は `fail/dense` の `write_quantized` (診断)。ランタイムは `elements_are_read_and_written_as_their_kind` (量子化した要素の復元)、`sizes_are_checked`、`convert_matches_the_kernels`、`kernels` の `quant.rs` の全部。
  - 通ることは <<FULL>> で確かめる (リーク 0 を含む)。
- [ ] 量子化の配置が GGML の `block_q4_0`・`block_q8_0` とバイト単位で一致する (固定の入力と期待のバイト列で確かめる)
  - 固定の入力と期待のバイト列 (19-dense-simd.md §6.4 の 1・2): `crates/cirka-kernels/src/tests/quant.rs` の `q4_0_hand_derived_bytes` (18 バイト、`00 40 80 91 …`)・`q8_0_hand_derived_bytes` (34 バイト)・`exact_inputs_with_a_power_of_two_scale`・`zero_blocks`・`dequantization_takes_every_byte`・`raw_blocks_with_minus_128_dequantize_exactly`、GGML の C の参照を写した関数との乱数の比較 `quantization_matches_the_transcription_of_the_ggml_reference` (`unit`)。f16 の尺度は `half.rs` の `every_f16_pattern_converts_to_f32_and_back` (§6.4 の 3)。
  - ランタイムは `convert_matches_the_kernels` と `simd_conversions_match_the_scalar_ones` (量子化・復元の出力がバイト単位で一致、`runtime`)。v2 の run 試験は `dense_quant` (`byteAt` で Q4_0 の先頭 4 バイト、Q8_0 の 1〜3 バイトと復元した値の全部)。18・34 バイトのすべてを `byteAt` で出す run 試験はなく、ブロックの全バイトは単体試験が受け持つ。
  - 実物の GGUF との比較は Phase 6 (§6.4 の末尾)。通ることは <<FULL>>。
- [ ] 範囲の外や形の誤りでパニックせず、誤りの値か診断になる
  - 診断: `fail/dense` の 6 つ (`f32_for_q8`・`unique_after_write`・`write_quantized`・`float_read_int_array`・`int_into_float`・`int_write_float_array`、`cirkalang_type_errors` の `dense` の群、`cirkalang-run`)。誤りの値: `dense_slice`・`dense_errors`・`dense_thaw_failed`。誤りで止まる: `dense_thaw_out_of_range`・`dense_errors_fail*` (終了コード 1 と文)、`tests/mir/run/dense_first_error`・`tests/core/run/dense_unwind_*` (`misc`)。ランタイムは `sizes_are_checked`・`an_error_ends_a_program_that_does_not_unwind`・`the_messages_are_those_of_the_kernels`、`cirka-kernels` の `*_reports_bad_shapes` と `bad_shapes_are_errors_not_panics` (`unit`)。通ることは <<FULL>>。
- [ ] 同じプログラムの結果が、MIR インタプリタ・VM (`--interp`)・スカラーに固定したネイティブ (`CIRKA_DENSE_KERNELS=scalar`) でビット単位で一致する
  - 木にある試験: `run/v010/dense_scalar_matches_interp` (すべてのカーネルの結果のビットを出す。`cirkalang_run` が -O0・-O2 のインタプリタ・VM・ネイティブの標準出力を `.stdout` と比べる。`requires:` なし)。ただしネイティブは既定の経路 (CI の走者は AVX2) で動き、FMA を使う `dot`・`gemv`・`gemm`・量子化の内積は和が正確な入力だけ。`CIRKA_DENSE_KERNELS=scalar` を付けてネイティブを動かす試験は、`crates/cirka-runtime/src/dense/tests.rs` の `the_variable_pins_the_scalar_kernels` (子のプロセスで、`kernelPath` 相当の `cirka_dense_kernels` が 0 になること) だけである。
  - 設計 (19-dense-simd.md §9.5) の、`dense_kernels_bits.cirka` を `CIRKA_DENSE_KERNELS=scalar` のネイティブとインタプリタで比べる専用の試験は、木にない (`tests/*.rs` と `scripts/` に `CIRKA_DENSE_KERNELS` を設定するところがない)。このため、条件の文言のとおりには示せていないので、チェックしない。
- [ ] `Dense` を使わないプログラムの LLVM IR が変わらず (`ir_hashes`)、実行ファイルにカーネルの記号がない (`nm` の試験)
  - `nm` の試験: `tests/cirkalang.rs` の `dense_not_linked_when_unused` (`Dense` のないプログラムの実行ファイルに `dense`・`cirka_kernels`・`powf`・`cosf`・`sinf` の記号がなく、`dense_basic` には `cirka_dense_new` がある。`cirkalang-rest`、`#[ignore]` なし)。宣言を使った分だけ足すことは `cirkalang-lower` の単体 (`unit`)。
  - IR の不変: 変更前 (b7cec28c) との比較は `ir_hashes` の門で行う (`tests/ir_hashes.rs` は `#[ignore]` で、`misc` に `ci-filter` の制御行を付けたときだけ動く)。<<P1>>
  - 通ることは <<FULL>> と <<P1>>。
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - 追加した試験は上の各項と、U1〜U4b のメモのとおり。<<FULL>> とメモリの検査 <<MC-DENSE>> (valgrind の memcheck で `dense_` の run 試験) の後にチェックする。

## メモ

- 2026-12-27 設計 (P4-1 の設計の単位): 19-dense-simd.md と ADR-366〜369 を書いた。作業内容を実装の単位 U1〜U4 に分けた (U5〜U7 は FEAT-0329・0330)。
  受け入れ条件はそのまま残し、レビューの求めで 2 つ足した (インタプリタとの一致、使わないプログラムにカーネルを入れないこと)。
  元の条件に誤りはなかった。「切り出しの借用」は、ランタイムのオブジェクトではなく配列・先頭・長さのライブラリの値にした (ADR-367)。
- 2026-12-27 レビューの修正: 「書けるならそのまま、でなければ写す」を、借用する検査 (`cirka_dense_writable` の `case`) から、引数を消費する外部関数 `cirka_dense_unique` に変えた (19-dense-simd.md §8.1、ADR-366)。
  借用する検査は、インライン化の後に後の使用の `dup` が検査の後に置かれ、その場の書き込みが元の値に見えうる。U3 は最初にこれを MIR の試験で再現する (§9.4)。
- 2026-12-27 U1 (`crates/cirka-kernels`): 種類の表・f16/bf16 (f32 と f64 から直に丸める)・Q4_0/Q8_0 の量子化と復元 (GGML の参照と同じ)・要素の読み書きと `convert`・スカラーの参照のカーネル (`dot`・`axpy`・`scale`・`add`・`mul`・`gemv`・`gemm`・`rmsnorm`・`softmax`・`rope_cache`・`rope`)・自前の `exp` (Cephes の形、1 ulp 以内) を入れた。
  配列はバイト列のスライスで受け取り、短い・形が合わない入力は `KernelError` で返してパニックしない (19-dense-simd.md §8.7 に追記)。設計に足した細部: `F32` → 整数の `convert` の丸め (§6.2)、量子化した `gemv` の転置と `gemm` の k = 0 (§7.1、§7.4)。
  試験 (`cargo test -p cirka-kernels`、CI の `unit`): f16 の全 65536 個の往復と、f32 → f16・bf16 の境目 (約 260 万個と約 33 万個) の独立な参照との比較、§6.3 の手で導いたバイト列、GGML の参照の写しとの乱数の比較、−128 を含む生のブロックの内積、各カーネルの定義との一致 (ビット単位) と §7.3 の上限、`exp` の ulp、誤りの値。
  U1 は CI の確認待ち (このセッションではビルドしていない)。残りは U2〜U4 と、作業内容の最後の「回帰の試験」。
- 2026-12-27 U2 (ランタイムの `DENSE`、`crates/cirka-runtime/src/dense/`): オブジェクト (kind 12、データは確保した位置から計算した 64 バイト境界、`nptr = 1` の持ち主の欄を `ptr_fields` が `(3, nptr)` で返す)・`cirka_dense_unique` (引数を消費し、書けなければ写して `array_copies` に数える)・§8.2 の全 28 の入口 (スカラーの経路で `cirka-kernels` を呼ぶ。`cirka_dense_kernels` は 0)・`cirka_rt.h`・05-runtime.md §1 の表を入れた。
  決めた細部 (19-dense-simd.md を直した): 空の配列も `40 + 56` = 96 バイトで、データのアドレスはオブジェクトの中の 64 バイト境界 (§5.2)。`array_copies` は `unique` の写しだけを数える (§5.2)。誤りを保留にしたときの返り値 (0・0.0・null)、範囲の数え方、`map` の番号、`rope_cache` の `pos` は整数 (§8.2)。誤りの分け方: `dense: bad length` を足し、書けない出力は `dense: aliased output` (§8.3)。`rmsnorm` の平方根は `sqrtss`/`fsqrt` (asm)、`rope_cache` は C の `powf`・`cosf`・`sinf`。
  試験 (`crates/cirka-runtime/src/dense/tests.rs`、CI の `runtime` の段の `cargo test -p cirka-runtime --lib` で debug と release): 長さ 0・1・31・32・160・161・2 MiB 超のデータの境界 (既定のアロケータと、子のプロセスで `CIRKA_ALLOC=system`)・写し・解放・漏れ 0、手で作った `nptr = 1` の配列 (書けない・`unique` が写す・解放で持ち主も死ぬ)、`unique` の参照数 1・2・共有、`cirka_dense_new` の大きさの検査 (負・32 の倍数でない・2⁶²・2⁶¹・知らない番号)、要素の読み書き・バイト列・語・C のメモリとその誤り、中止の様式 (子のプロセスで終了コード 1 と文)、各入口と `cirka-kernels` の結果の比較 (ビット単位、NaN どうしは等しい。−128 を含む生のブロックの内積は正確な整数の和)、行列の形の桁あふれ・範囲の外・書けない出力・重なり、`cirka_rt.h` の宣言、`cycles.rs` の持ち主を通る循環。
  U2 は CI の確認待ち (このセッションではビルドしていない)。残りは U3・U4 と「回帰の試験」。
- 2026-12-27 U3 (コンパイラとインタプリタ、`Std.Dense` の前半): §9.4 の再現の試験、`CONSUMING_EXTERNS` (`cirka_dense_unique` の引数 0 を `Own::Owned`。Perceus・検証器・借用推論はすでに外部関数の `Own` を読むので、ほかの変更はない)、`ww.rs` の `QUIET_EXTERNS`・`WRITE_EXTERNS` と `raising_extern` (28 の入口のうち 25)、prim 表の `Dense` と `primDense*` (23 個)、lowering (`Any` と `extern`、書く prim と `thaw` は `cirka_dense_unique` を先に呼ぶ)、MIR インタプリタの `DENSE` (`interp_dense.rs`、VM も同じ `call_extern`)、`Std.Dense` (作る・長さと種類・読み書き・`thaw`/`copy`・変換と量子化・バイト・`addr`/`touch`/`store`/`load`・`kernelPath`) を入れた。
  レビューの求め (検査を 1 つに): アドレスの要らない検査を `cirka_kernels::check` に移し、ランタイムの入口とインタプリタの両方がそれを呼ぶ (19-dense-simd.md §8.3 に順序を書いた)。決めた細部: 宣言は `dense.core` から使った分だけ足す (§8.1・§8.8)、`RealElem` と `I` の付く名前 (§4.2)、インタプリタの書けることと統計 (§8.7)、§9.4 の結果 (ランタイムの `set_f` の書けることの検査で、借用する形は 1.0 ではなく `dense: aliased output` で止まりうる。どちらも再現とみなす)。`lend` から持ち出した値の `dense_alias` の場合は `lend` とともに U4 で足す。
  試験: `cirka-mir` の単体 (§9.4 の -O0/-O2 の MIR とインタプリタ、`unique` が消費すること、28 の入口と `cirka_rt.h`・`ww.rs` の表・`raising_extern` の照合、インタプリタの `unique` の参照数 1・2・`bytes`・誤りと重なり)、`cirkalang-lower` の単体 (使った関数だけの宣言)、`cirka-kernels` の `check` の単体、`tests/mir/run/dense_first_error` (誤りが 2 つの引数の組・書けない出力・重なり・重ならない範囲。インタプリタ・VM・ネイティブ)、`run/v010` の `dense_basic`・`dense_quant`・`dense_alias` (thaw の後の元の値・2 回の thaw・インライン化される補助関数・閉包の捕捉・読む → 書く → 読む)・`dense_ffi` (C の補助)、`fail/dense` (4 つ)、`dense_not_linked_when_unused`。
  U3 の CI: 52100609847 で 2 件 (`modify` の `read` に `RealElem` の制約がない E1253、MIR の試験が `extern fn` の宣言の行を呼び出しと取り違えた) → 2d7462e9 で直し、52106258286 で lint・unit・runtime (TSan)・cirkalang-run 155/0・cirkalang-rest が成功。手で書いた `fail/dense` の `.stderr` 4 本は bless で変わらなかった。`Std.Dense` の書式 (空白だけ) を当てた。§9.4 は -O0・-O2 とも `dense: aliased output`。残りは U4 と「回帰の試験」。
- 2026-12-27 U4 (`Std.Dense` のカーネルの API): コンパイラにカーネルの prim がない (U3 の prim 表の漏れ) ことが分かり、BUG-0300 に起票した (足す prim の名前と型・lowering の形・登録する場所のすべて・修正の試験)。U4 は `crates/` を変えないので、カーネルを使わない部分だけを入れた:
  `DenseError`・`Made` (構築子 `MadeOk`/`NotMade`)・`Out` (`Done`/`Failed`)・`outArray`・`tryNew`・`tryWrite`・`tryWriteI`、`Slice`・`Mat` (`slice`・`whole`・`mat`・`row` と中身を読む関数)、`lend`、借用の `lengthB`・`readB`・`writeB`・`modifyB`・`readIB`・`writeIB`。決めた細部は 19-dense-simd.md §4.3・§4.4・§4.5・§9.3。
  レビューの場合 (共有の `x` を `catch` の中で `thaw` し、範囲の外に書く): CirkaLang には FEAT-0302 まで `catch` がないので、(a) `tryWrite` の形 (`dense_thaw_failed`、誤りの値と変わらない写し、`x` は元のまま、漏れ 0)、(b) 誤りで止まる形 (`dense_thaw_out_of_range`、終了コード 1、文 `dense: out of bounds` は `dense_raw_write_reports_out_of_bounds` がインタプリタ -O0/-O2 とネイティブで確かめる)、(c) Core の `prim catch` (`tests/core/run/dense_unwind_copy`・`dense_unwind_kind`、`cirka_dense_unique` の写しに範囲の外・種類の誤りの書き込み、アンワインドで写しが 1 回だけ解放され、`x` は元のまま、漏れ 0) で代えた。`catch` が入ったら元の形を `dense_errors` に足す (FEAT-0302 の作業内容)。
  U3 が U4 に残した `lend` から持ち出した値の場合は `dense_slice` の `lendKeep`・`lendSlice`。カーネルの関数とその試験 (`dense_kernels`・`dense_errors`・`dense_errors_fail`・`dense_kernel_order`・`dense_scalar_matches_interp`) は差分 `scratchpad/p4/u4-kernels.patch` にした (U4b が BUG-0300 の修正とともに当てる)。
  U4 は CI の確認待ち (このセッションではビルドしていない。`.stdout` は手で導いた値、`fail/dense` の `.stderr` は bless で直すことがある)。残りは U4b と「回帰の試験」。
- 2026-12-27 U4b (BUG-0300 とカーネルの API): レビューの修正を先に入れた。列が 0 の行列の `row` は `先頭 + i × stride` を計算せず、行列の先頭から始まる空の切り出しを返す (配列の外の先頭や桁あふれで、カーネルが `dense: out of bounds` で止まっていた。`dense_slice` に 2 行、19-dense-simd.md §4.4 に 1 行)。
  次に 7 つのカーネルの prim (BUG-0300) と U4 の差分を当てた。差分の直し: `dense_kernels` のリストの連結を `append` に (`++` は `String` だけ)、`Prelude.length` を `length` に、100 桁を超える行を分けた。`dense_kernels` に、空の行列 (配列の末尾から 5 行 0 列) と空の行をすべてのカーネルに渡して誤りにならない場合を足した。
  `dense_scalar_matches_interp` の `.stdout` は bless で作る。ほかの `.stdout` は手で導いた値 (インタプリタとネイティブで同じになるよう、`dot`・`gemv`・`gemm`・量子化の内積は和が f32 で正確な入力だけ、`softmax`・`rmsnorm`・`ropeCache` の不正確な値は許容幅で `ok`)。CI の確認待ち。
