# BUG-0300: CirkaLang の prim 表と lowering に、密数値配列のカーネルの prim がない

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0328 U4 (`Std.Dense` のカーネルの API)
- 関連: FEAT-0328, 19-dense-simd.md §4.6・§8.1・§8.2

## 現象

U3 は prim 表 (`tt.rs`) と lowering に `primDense*` の 23 個を足したが、カーネルの prim がない。
ランタイム (`cirka_dense_map`・`rmsnorm`・`rope_cache`・`rope`・`dot`・`gemv`・`gemm`)・MIR インタプリタ (VM も)・`ww.rs` の表・`raising_extern` にはすでにあるが、
`Std.Dense` から呼ぶ道がない。`Std.Dense` に `private prim primDenseDot : …;` と書いても、prim 表にない名前なので elab が受け付けない。
U4 は `crates/` を変えない単位なので、カーネルの関数とその試験を入れられない。

## 再現手順

`lib/cirkalang/std/Std/Dense.cirka` に下の「足す prim」の宣言を 1 つ書き、それを使う v2 のプログラムを `cirka check` する。

## 期待される動作

`Std.Dense` が下の 7 つの prim を宣言して、カーネルの関数 (§4.6 の「カーネル」の群) を書ける。

## 原因

U3 の prim 表の漏れである。19-dense-simd.md §12 の U3 の「prim 表・lowering」に、カーネルの prim が入っていなかった。ランタイムとインタプリタの側 (U2・U3) は揃っている。
この修正は FEAT-0328 の残り (U4 の後半、単位 U4b) にあたる。

## 修正の内容

### 足す prim (`Std.Dense` の宣言。U4 の差分 `u4-kernels.patch` がこの名前と型で使う)

```text
private prim primDenseMap :
  [implicit a : Type, implicit b : Type] ->
    Int -> Float -> Dense a -> Int -> (lin u : Unique (Dense b)) -> Int -> Int -> Unique (Dense b);
private prim primDenseRmsnorm :
  [implicit a : Type, implicit b : Type, implicit c : Type] ->
    Dense a -> Int -> Dense b -> Int -> (lin u : Unique (Dense c)) -> Int -> Int -> Float ->
    Unique (Dense c);
private prim primDenseRopeCache :
  [implicit a : Type] -> (lin u : Unique (Dense a)) -> Int -> Int -> Int -> Float -> Unique (Dense a);
private prim primDenseRope :
  [implicit a : Type, implicit b : Type] ->
    Dense a -> Int -> (lin u : Unique (Dense b)) -> Int -> Int -> Unique (Dense b);
private prim primDenseDot :
  [implicit a : Type, implicit b : Type] -> Dense a -> Int -> Dense b -> Int -> Int -> Float;
private prim primDenseGemv :
  [implicit a : Type, implicit b : Type, implicit c : Type] ->
    Int -> Int -> Int -> Float -> Dense a -> Int -> Int -> Dense b -> Int -> Float ->
    (lin u : Unique (Dense c)) -> Int -> Unique (Dense c);
private prim primDenseGemm :
  [implicit a : Type, implicit b : Type, implicit c : Type] ->
    Int -> Int -> Int -> Int -> Int -> Float -> Dense a -> Int -> Int -> Dense b -> Int -> Int ->
    Float -> (lin u : Unique (Dense c)) -> Int -> Int -> Unique (Dense c);
```

引数の順はランタイムの関数 (§8.2) と同じ。`Int` は `I#` を、`Float` は `F#` を外して `Int#`・`Double#` で渡す。

| prim | 引数の数 (`skeleton`) | 呼ぶ関数 | 形 |
|---|---|---|---|
| `primDenseMap` | 7 | `cirka_dense_map(op, alpha, x, xoff, y, yoff, n)` | その場: 引数 4 (y) を `dense_unique_then` で書けるようにし、`bv` を渡して `bv` を返す |
| `primDenseRmsnorm` | 8 | `cirka_dense_rmsnorm(x, xoff, w, woff, y, yoff, n, eps)` | その場: 引数 4 (y) |
| `primDenseRopeCache` | 5 | `cirka_dense_rope_cache(cs, csoff, pos, d, base)` | その場: 引数 0 (cs) |
| `primDenseRope` | 5 | `cirka_dense_rope(cs, csoff, y, yoff, n)` | その場: 引数 2 (y) |
| `primDenseDot` | 5 | `cirka_dense_dot(x, xoff, y, yoff, n) -> Double#` | 純粋: `Con("F#", [], [extern])` (`dense_index` と同じ形) |
| `primDenseGemv` | 12 | `cirka_dense_gemv(trans, rows, cols, alpha, a, aoff, lda, x, xoff, beta, y, yoff)` | その場: 引数 10 (y) |
| `primDenseGemm` | 16 | `cirka_dense_gemm(ta, tb, m, n, k, alpha, a, aoff, lda, b, boff, ldb, beta, c, coff, ldc)` | その場: 引数 13 (c) |

その場の prim は `Prim::DenseConvert` と同じ形にする: `self.skeleton(ty, N, |a, r| …)` の中で、`Int` の引数を `unbox_ints`、`Float` の引数を
`self.unbox(e, "F#", "Float", c::Type::double(), r.clone(), |x| …)` で外し (入れ子にする)、出力の配列を
`self.dense_unique_then(out, |bv| self.dense("cirka_dense_…", args))` に渡す。入力の配列 (`Dense a`) はそのまま (借用) 渡す。
`cirka_dense_unique` が出力を消費するので、`CONSUMING_EXTERNS` は変えない (19-dense-simd.md §8.1)。

### 登録する場所 (`primDenseConvert` を端から端までたどった結果)

| 場所 | ファイルと関数 | 要る変更 |
|---|---|---|
| prim の列挙 | `crates/cirkalang-elab/src/tt.rs` の `enum Prim` (`DenseConvert` は 464 行付近、`// Dense numeric arrays` の群) | 7 つの変種を足す |
| prim の名前の表 | 同じファイルの名前と変種の表 (`("primDenseConvert", Prim::DenseConvert)`、691 行付近) | 7 行を足す |
| prim の型 | なし (型は `Std.Dense` の `prim` の宣言から取る。表は名前だけ) | — |
| 型の prim の一覧 | `tt.rs` 784 行付近・`cirkalang-lower/src/lib.rs` 1564 行付近・`elab.rs` 1717 行付近は型 (`Prim::Dense`) だけの一覧 | 変えない |
| lowering | `crates/cirkalang-lower/src/lib.rs` の prim の `match` (`Prim::DenseConvert => self.skeleton(ty, 5, …)`、2267 行付近)。補助は `dense`・`dense_unique_then`・`unbox_ints`・`unbox` (2570〜2640 行付近) | 7 つの腕を足す。`self.dense(…)` を通すと `dense_externs` に記録され、宣言が足される |
| extern の宣言 | `crates/cirkalang-lower/src/dense.core` (`add_dense_externs` が使った分だけ読む) | 下の 7 行を足す |
| 効果の表 | `crates/cirka-core/src/ww.rs` の `QUIET_EXTERNS` (`cirka_dense_dot`、218 行付近) と `WRITE_EXTERNS` (`map`・`rmsnorm`・`rope_cache`・`rope`・`gemv`・`gemm`、249〜254 行付近) | すでにある。変えない |
| 誤りを保留にする関数 | `crates/cirka-mir/src/ir.rs` の `DENSE_RAISING_EXTERNS` (`raising_extern`、1138 行付近) | 7 つともすでにある。変えない |
| 消費する引数 | `crates/cirka-mir/src/lower.rs` の `CONSUMING_EXTERNS` (320 行付近) | 変えない (消費は `cirka_dense_unique` だけ) |
| MIR インタプリタと VM | `crates/cirka-mir/src/interp_dense.rs` の `dense_extern` (`"cirka_dense_map"` 239 行〜`"cirka_dense_gemm"` 337 行付近)。VM は同じ `call_extern` を通る | すでにある。変えない |
| ランタイム | `crates/cirka-runtime/src/dense/abi.rs` (556〜850 行付近) と `include/cirka_rt.h` (323〜334 行) | すでにある。変えない |
| lint・整形・LSP の prim の一覧 | `cirkalang-lint`・`cirkalang-fmt`・`cirkalang-lsp` に prim の名前の一覧はない (`primDenseKernels` を含むのは `tt.rs` だけ) | なし |
| 単体試験 | `crates/cirkalang-elab/src/tests.rs` 3487 行付近は型の prim の一覧なので変えない。`crates/cirkalang-lower/src/tests.rs` 639 行付近 (`primDense*` の lowering の試験の例) | 必要なら足す |

`dense.core` に足す宣言 (ランタイムの C の型と同じ):

```text
(extern cirka_dense_map (Int# Double# Any Int# Any Int# Int#) Int#)
(extern cirka_dense_rmsnorm (Any Int# Any Int# Any Int# Int# Double#) Int#)
(extern cirka_dense_rope_cache (Any Int# Int# Int# Double#) Int#)
(extern cirka_dense_rope (Any Int# Any Int# Int#) Int#)
(extern cirka_dense_dot (Any Int# Any Int# Int#) Double#)
(extern cirka_dense_gemv (Int# Int# Int# Double# Any Int# Int# Any Int# Double# Any Int#) Int#)
(extern cirka_dense_gemm (Int# Int# Int# Int# Int# Double# Any Int# Int# Any Int# Int# Double# Any Int# Int#) Int#)
```

### インタプリタとネイティブの違い

引数の順と型は、7 つともインタプリタ (`interp_dense.rs` の添字) とランタイム (`abi.rs`・`cirka_rt.h`) で同じ (確かめた)。違いは計算の中身だけ:

- `rope_cache`: インタプリタは Rust の `f32::powf`・`cos`・`sin`、ランタイムは C の libm の `powf`・`cosf`・`sinf` (19-dense-simd.md §7.6、§8.7)。
  Linux ではどちらも glibc の libm になる見込みだが、OS で変わりうるので、試験は許容幅で比べる。
- `dot`・`gemv`・`gemm`: U5 の後、ネイティブは SIMD と FMA を使い、§7.3 の誤差の中でインタプリタと違う。U5 の前は、どちらも `cirka-kernels` のスカラーの経路で、ビット単位で一致する。
- `rmsnorm` の平方根: インタプリタは `f32::sqrt`、ランタイムは `sqrtss`。どちらも正しく丸めるので一致する。
- インタプリタの `cirka_dense_dot` は、結果の f32 を `f64::from` で広げる。ランタイムも f32 の結果を f64 で返す (`real_result`)。

## 修正

- [x] 回帰テスト: U4 の差分 (`dense_kernels`・`dense_errors`・`dense_scalar_matches_interp`・`dense_kernel_order`) を当てて通す。`cirkalang-lower` の単体試験に、その場の prim 1 つと `primDenseDot` の lowering を足す
- [x] 修正: 上の表の `tt.rs`・`cirkalang-lower/src/lib.rs`・`dense.core`
- [x] 試験 (入口と prim の対応): ランタイムの `cirka_dense_*` の入口 (`cirka_rt.h` か `abi.rs` の `extern "C"` の一覧) と、lowering が呼ぶ入口 (`dense.core` の宣言と `self.dense(…)` の呼び出し) を比べる。prim のない入口は除外の一覧に置き、1 つずつ理由を書く (例: `cirka_dense_writable` は試験と診断のためだけ、§8.2)
- [x] 試験 (同じ配列を出力と入力に): 書くカーネルのすべて (`map` の 5 つの演算・`rmsnorm`・`rope`・`gemv`・`gemm`・`convert`) で、`thaw x` を出力に、`x` を入力に渡す。結果が正しく、`x` が元の値のままであることを、インタプリタ・VM・ネイティブで確かめる

## メモ

- 2026-12-27 U4 が見つけた。U4 は `crates/` を変えないので、カーネルを使わない部分 (切り出し・行列・`Made`/`Out`・`lend`・借用) だけをコミットし、
  カーネルの API と試験は差分にして残した (後の単位 U4b が、この修正とともに当てる)。
- 2026-12-27 U4b が直した (CI の確認待ち)。`tt.rs` に 7 つの変種と名前、`cirkalang-lower/src/lib.rs` に lowering (引数の並びを表 `KArg` で書く `dense_kernel`。`Int`/`Float` を外し、出力は `dense_unique_then`、出力のない `dot` は `F#` で包む)、`dense.core` に 7 行。
  単体試験は `dense_kernel_primitives_write_in_place_or_return_a_float` (その場の `primDenseMap` と純粋な `primDenseDot`) と `dense_runtime_entry_points_have_primitives` (`cirka_rt.h` と `abi.rs` の 28 の入口、lowering が呼ぶ文字列、`dense.core` の宣言を比べる。除外は `cirka_dense_writable` だけ)。同じ配列の試験は `tests/cirkalang/run/v010/dense_same_array`。
- 2026-12-27: CI で確かめた。U7 の bless の実行 52135303099 (06a07124) が緑で、パッチは q4gemv の check の 2 行だけ (U4b の手書きの期待出力はそのまま一致)。IR (u4b-ir 52130660449 と irbase-a582 の比較): 変わったのは dense_alias・dense_basic・dense_ffi・dense_quant の release と #debug の 8 本で、どれも +531 バイト。`dense.core` に足した 7 つの extern の宣言 (map・rmsnorm・rope・gemv・gemm・convert・dot の入口) の分 (レビューの読み)。ほかの 868 本は同じ。Phase 4 の第 2 のまとまり (feat/p4-batch2) で feat/phase4 に入る。
