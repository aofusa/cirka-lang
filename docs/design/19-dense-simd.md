# 19. 密数値配列・量子化ブロック・SIMD のカーネル (Phase 4 P4-1)

Phase 4 の P4-1 (FEAT-0328〜0330) で、箱に入れない連続した数値の配列 `Std.Dense` と、その上の数値カーネルを入れる。
Phase 5 (ゲーム) と Phase 6 (Windows・macOS での LLM の推論) の土台になる。
配列は CirkaLang の prim 表・lowering・ランタイム・MIR インタプリタを横切るので、コードを書く前に表現を決める。

設計判断は [00-overview.md](00-overview.md) の ADR-366〜ADR-369。

| ADR | 内容 | 節 |
|---|---|---|
| ADR-366 | 型 `Dense a` (要素の種類は空の印の型)・`UArray` と分ける理由・Core では `Any` と外部関数 | §2〜§4、§8.1 |
| ADR-367 | 記憶域 (オブジェクトの種類 `DENSE`・64 バイト境界・持ち主の欄)・切り出しはライブラリの値 | §5 |
| ADR-368 | 数値の形式 (GGML と同じブロック・丸め) と、カーネルの意味・足し合わせの順序・許す誤差 | §6、§7 |
| ADR-369 | ランタイムの関数の規約・検査の場所・CPU による振り分け・インタプリタとの共有 (`cirka-kernels`)・計測 | §8〜§10 |

## 1. 目的と範囲

### 1.1 目的

- 要素が `f32`・`f16`・`bf16`・`i8`・`u8`・`i32` の配列と、ブロックで量子化した `Q4_0`・`Q8_0` の配列を持つ。
- 量子化の配置は GGML (GGUF) とバイト単位で同じにする。Phase 6 でモデルの重みを変換せずに使う。
- 一意な配列はその場で書き換え、共有した配列は写さずに読む (Perceus の参照数で値の意味を保つ)。
- 基本のカーネル (`dot`・`axpy`・`gemv`・`sgemm`・量子化の内積・`rmsnorm`・`softmax`・`rope`) を、ランタイムの中に x86_64 (AVX2・FMA・F16C) と arm64 (NEON) とスカラーの版で持つ。
- `sgemm` と `Q4_0` の積で、Rust・C の `-O3` の版の 0.9 倍以上の速さを出す (§10)。

### 1.2 範囲の外 (Phase 4 ではしない)

- スカラーの `Float32` 型 (§3)。
- 複数のスレッドでのカーネル。Phase 4 のカーネルは呼んだスレッドだけで動く (§8.6)。
- メモリに写像したファイルを記憶域にする配列 (GGUF の重み)。欄だけ用意する (§5.3)。
- 次元を型に持つ行列 (`Mat m k`)。Phase 4 は実行時の検査と誤りの値にする (§4.5、§13)。
- GPU (Vulkan) へのデータの受け渡しの最適化。アドレスと写しの関数だけ用意する (§4.6)。

## 2. `UArray` との関係 (ADR-366)

`UArray a` (ADR-068、spec-v0.0.2.md §7.3) は、要素を 8 バイトの語で持つ箱なしの配列である。
`Dense a` はそれとは別の型にする。

| | `UArray a` | `Dense a` |
|---|---|---|
| 要素 | `Unbox` の型 (`Int`・`UInt`・`Float`・`Char`・`Bool`)。どれも 1 語 | `f32`・`f16`・`bf16`・`i8`・`u8`・`i32`・`Q4_0`・`Q8_0`。1〜4 バイトか、32 要素のブロック |
| 表現 | BYTES オブジェクト。データは先頭から 16 バイト目 (16 バイト境界) | オブジェクトの種類 `DENSE`。データは 64 バイト境界。要素の種類をヘッダに持つ |
| 要素の読み書き | Core の基本演算 (`bytes_get64` など)。生成コードの中で 1 命令 | ランタイムの関数の呼び出し (§8.1) |
| 一括の処理 | CirkaLang のループ | ランタイムのカーネル |
| 記憶域 | いつもオブジェクトの中 | オブジェクトの中か、ほかのオブジェクト (写像したファイル) の中 (§5.3) |

分ける理由:

- `UArray` の長さは「バイト数 ÷ 8」で、読み書きは語の基本演算である。1〜2 バイトの要素やブロックを入れると、表現と基本演算が変わり、既存のプログラムの IR が変わる (IR の同一性のゲート、10-testing.md §6.2)。
- `Unbox` は「1 語との相互変換」を表すトレイトで、ブロック単位の量子化は表せない。
- カーネルが要素の種類を実行時に確かめるには、種類をオブジェクトが持つ必要がある (§8.3)。`UArray` の要素の型は消去される。
- 64 バイト境界と外部の記憶域は、`UArray` のすべての配列に払わせる費用ではない。

使い分け:

- 一般の `Int`・`Float` (f64) の算法 (並べ替え・動的計画法・ステンシル) は `UArray`。要素の読み書きが速い。
- 低い精度の数値の大きな配列、カーネルで処理するデータ、ファイルや GPU と受け渡すデータは `Dense`。
- 両者の間は `fromUArray`・`toUArray` で写す (§4.6)。

## 3. スカラーの型

CirkaLang の数は `Int` と `Float` (f64) だけである。Phase 4 ではこのままにする。

- 要素は `Float` か `Int` として読み書きする。`f32`・`f16`・`bf16` への書き込みは f64 から直に最近接偶数に丸める (§6.2)。
- 一括の処理はカーネルで行う。CirkaLang の中で f32 の算術はしない。
- `Float32` 型は後の作業にする。入れると、Prelude の数のトレイト・リテラル・lowering・Core の `Float#` に当たる表現・MIR の型・コード生成のすべてに 1 つずつ足すことになる。Phase 4 と Phase 6 の用途は、カーネルに処理を任せれば要らない。Phase 5 の物理演算で f32 の算術が CirkaLang の中で必要になったら、そのとき計測とともに決める。

## 4. 型と API (ADR-366)

### 4.1 要素の種類

要素の種類の番号は GGML の `ggml_type` の値にする。GGUF のテンソルの型の値をそのまま使える。`u8` は GGML にないので、私用の範囲 (0x8000 以上) に置く。

| 印の型 | 番号 | 単位 | 単位のバイト数 | 要素の読み書き | 長さの条件 |
|---|---|---|---|---|---|
| `F32` | 0 | 1 要素 | 4 | `Float` | なし |
| `F16` | 1 | 1 要素 | 2 | `Float` | なし |
| `Q4_0` | 2 | 32 要素 | 18 | 読むだけ (`Float`、復元した値) | 32 の倍数 |
| `Q8_0` | 8 | 32 要素 | 34 | 読むだけ (`Float`、復元した値) | 32 の倍数 |
| `I8` | 24 | 1 要素 | 1 | `Int` | なし |
| `I32` | 26 | 1 要素 | 4 | `Int` | なし |
| `BF16` | 30 | 1 要素 | 2 | `Float` | なし |
| `U8` | 0x8000 | 1 要素 | 1 | `Int` | なし |

量子化した配列の 1 要素だけを書くことはしない (ブロックの尺度が変わるので、ほかの 31 要素も変わる)。書くときは f32 の配列から一括で量子化する。

### 4.2 型

`Std.Dense` (`lib/cirkalang/std/Std/Dense.cirka`) に置く。

```text
prim Dense : Type -> Type;          -- 要素の種類 a の配列 (不変、variance は Inv)
data F32 -> Type {}                 -- 要素の種類の印 (値はない)。F16, BF16, I8, U8, I32, Q4_0, Q8_0 も同じ
trait Elem(a)       { fn denseNew(Int) -> Unique (Dense a); ... }   -- 種類の番号を知る
trait FloatElem(a)  { ... }         -- F32, F16, BF16: Float で読み書き
trait IntElem(a)    { ... }         -- I8, U8, I32: Int で読み書き
trait RealElem(a)   { ... }         -- F32, F16, BF16, Q4_0, Q8_0: Float で読む (量子化は復元した値)
trait QuantElem(a)  { ... }         -- Q4_0, Q8_0: 一括の量子化・復元
```

- U3 で決めた細部: 読むだけの種類 (量子化) があるので、`Float` で読む `RealElem` と、`Float` で書く `FloatElem` を分けた (`!`・`get`・`read`・`toList` は `RealElem`、`write`・`modify`・`fromList` は `FloatElem`)。`Int` の種類の関数は名前の末尾に `I` を付ける (`indexI`・`getI`・`readI`・`writeI`・`modifyI`・`fromListI`・`fromUArrayI`・`toListI`・`toUArrayI`)。一意な配列の要素数は `lengthU` (`UArray` の `length` と同じ形)、範囲を指定する変換は `convertInto(x, xoff, u, yoff, n)`、配列全体の変換は `convert` (結果の種類は型で決まる)。量子化した要素を書く・`Float` の配列に `Int` を書く・整数の配列を `Float` で読むのは型の誤り (`tests/cirkalang/fail/dense/`)。

- 型は `UArray a` と同じ形 (`Type -> Type`) にし、要素の種類は値を持たない空の型で表す。トレイトのメソッドが種類の番号を prim に渡す。辞書は全体特殊化で消える (ADR-068 と同じ)。
- 退けた案: `Dense : DType -> Type` (`DType` は閉じた列挙)。型の位置にデータの構築子を書く prim 型は今の prim 表にない。印の型なら `UArray` の仕組みがそのまま使える。種類ごとに別の型 (`DenseF32` など) にする案は、API が型の数だけ増える (ADR-068 で退けた理由と同じ)。
- 実行時には、要素の種類はオブジェクトのヘッダにもある (§5.1)。ランタイムは型を信用せず、カーネルの入口でヘッダの種類を確かめる (§8.3)。

### 4.3 所有権

`UArray` と同じ規則にする。

- 作る関数は `Unique (Dense a)` を返す。書き込みとその場のカーネルは `lin` の `Unique (Dense a)` を受け取って返す。
- `freeze` で共有の `Dense a` にする (費用なし)。共有の配列は何度でも読め、カーネルの入力に渡せる。渡すときは写さない。Perceus の借用推論 (04-memory-model.md §2.2) が入力を借用の引数にするので、参照数の操作もない。
- `thaw` は共有の配列を一意にする。参照数が 1 で記憶域を自分で持つなら同じオブジェクトを返し、そうでなければ写す (§5.4)。
- 一意な作業用の配列をカーネルの入力にするときは `lend` を使う。

  ```text
  fn lend[implicit a : Type, implicit b : Type](lin u : Unique (Dense a), f : Dense a -> b) -> (Unique (Dense a), b)
  ```

  中身は `freeze`・`f` の適用・`thaw` で、`f` が配列を結果に入れて持ち出さなければ `thaw` は写さない (参照数が 1 に戻っている)。持ち出したら写す。どちらでも値の意味は正しい。
- `Data.Borrow` の借用には、`UArray` と同じ形の `lengthB`・`readB`・`writeB` を用意する (`using`・`update` で書ける)。
- U4 で決めた細部: `lend` は `let x = freeze u; let y = f x; (thaw x, y)` で、`thaw` は消費する `cirka_dense_unique` なので、`f` が `x` を持ち出せば写す (§8.1)。借用の関数は `lengthB`・`readB`・`writeB`・`modifyB` と、`Int` の種類の `readIB`・`writeIB`。

### 4.4 切り出し

切り出しは、ランタイムのオブジェクトではなくライブラリの値にする。

```text
data Slice(a : Type) { private MkSlice (Dense a) Int Int; }      -- 配列・先頭・長さ
data Mat(a : Type)   { private MkMat (Dense a) Int Int Int Int; } -- 配列・先頭・行数・列数・行の間隔 (行優先)
```

- 作る関数が範囲を確かめる (0 ≤ 先頭、先頭 + 長さ ≤ 配列の長さ。行列は §5.5 の桁あふれも)。外なら誤りの値 (§4.5)。
- 要素は写さない。値は元の配列を参照するので、元の配列の参照数が増え、元の配列への書き込みは写しになる (値の意味)。
- カーネルは配列と先頭と長さを受け取る (§8.2)。切り出しのためのオブジェクトの確保はない。
- 一意な配列の一部へその場で書くカーネルは、出力の配列と先頭を引数に取る (`axpyAt` など)。
- U4 で決めた細部: 作る関数は `slice(arr, off, n)`・`whole(arr)`・`mat(arr, off, rows, cols, stride)`・`row(m, i)` で、`slice`・`mat`・`row` は `Result DenseError _` を返す。中身は `sliceArray`・`sliceStart`・`sliceLength`・`sliceToList`・`sliceToListI` と `matArray`・`matStart`・`matRows`・`matCols`・`matStride` で読む。
  検査の順はランタイムの `check` (§8.3) に合わせる: 切り出しは範囲 (`OutOfBounds`、`先頭 + 長さ` は計算せず `先頭 > 長さ − n` で比べるので桁あふれしない) の後に量子化のブロックの境目 (`BadLength`)。行列は負の次元 (`ShapeMismatch`)、量子化の列数と行の間隔の 32 の倍数 (`BadLength`)、`stride < cols` (`ShapeMismatch`)、広がり `(rows − 1) × stride + cols` の桁あふれ (`TooLarge`、掛け算の前に `rows − 1 > maxInt / stride` を比べる)、範囲 (`OutOfBounds`) の順。空の行列 (`rows` か `cols` が 0) は広がり 0。
  空の行 (`cols` が 0) は行列の先頭から始まる (`row(m, i)` は `先頭 + i × stride` を計算しない)。`mat` が確かめた先頭なので配列の中にあり、`i × stride` の桁あふれもない。
  `Int` は 2⁶³ で、ランタイムの `usize` (2⁶⁴) より先に桁あふれするので、ライブラリが `TooLarge` と言う形でも、`OrFail` の版のランタイムは `OutOfBounds` と言うことがある。
- 退けた案: 切り出しを、親を持ち主とするランタイムの見かけのオブジェクト (§5.3 の欄を使う) にする。切り出しごとに確保が要り、Phase 4 の用途 (行・ブロックの範囲) は先頭と長さの引数で足りる。欄は残すので、後で必要になれば足せる。

### 4.5 誤りの扱い

利用者の誤り (範囲の外・形の不一致・要素の種類の違い・大きさの桁あふれ) で、コンパイラもランタイムもパニックしない。

- 読む関数の失敗は `Result DenseError a` か `Maybe a` で返す。
- 一意な配列を返す関数は、線形な値を持つ和の型で返す。失敗しても配列を失わない。

  ```text
  data DenseError deriving (Eq, Show) { BadLength; OutOfBounds; ShapeMismatch; WrongElem; TooLarge; }
  data Made(a : Type) -> LType {                       -- 作る関数の結果
    Made : (lin u : Unique (Dense a)) -> Made a;
    NotMade : DenseError -> Made a;
  }
  data Out(a : Type) -> LType {                        -- その場のカーネルの結果
    Done : (lin u : Unique (Dense a)) -> Out a;
    Failed : DenseError -> (lin u : Unique (Dense a)) -> Out a;  -- 配列は変わっていない
  }
  ```

- `Made`・`Out` はこの形で U4 が使い、書き味を確かめる。
- U4 で決めた細部: `Made` の構築子は `Made` ではなく `MadeOk` にした。型と構築子が 1 つの名前の表 (`cirkalang-resolve` の `own`) に入るので、型と同じ名前の構築子は置けない。
  作る関数の誤りの版は `tryNew(n) -> Made a` (負か 32 の倍数でない `n` は `BadLength`、データのバイト数がランタイムの上限 `isize::MAX` の 8 の倍数 − 96 を超えれば `TooLarge`。トレイト `Elem` のメソッド `denseTryNew` が種類の番号を渡す)、
  書き込みの誤りの版は `tryWrite`・`tryWriteI` (`Out a`、範囲の外は `OutOfBounds` で配列は変わらない)。`outArray` は `Out` の配列を、書けたかどうかによらず取り出す。
- ライブラリは、ランタイムを呼ぶ前に、長さを読んで (`length`) 整数の算術で形を確かめ、誤りの値を返す。
- 形を確かめ済みのプログラムのために、失敗で実行時の誤り (`index out of bounds` と同じ仕組み、05-runtime.md §6) を起こす版 (`!`・`orFail`) も置く。`UArray` の `!` と同じ扱いである。
- ランタイムも入口ですべてを確かめる (§8.3)。正しく型のついたライブラリの呼び出しでは届かない安全網である。

### 4.6 API の一覧

名前は実装の単位で詰めてよい。種類は §4.1 の印の型。

| 群 | 関数 | 内容 |
|---|---|---|
| 作る | `new(n)`・`fromList`・`fromUArray`・`fromBytes(String)` | 0 で埋めた配列・リストから・`UArray Float`/`UArray Int` から・バイト列から (量子化したブロックのテストと、Phase 6 の写像の前の読み込み) |
| 長さ・種類 | `length`・`size`・`elemCode` | 要素数・データのバイト数・種類の番号 |
| 読み書き | `get`・`(!)`・`read`・`write`・`modify`・`readB`・`writeB` | §4.1 の型で。`get` は `Maybe` |
| 一意性 | `freeze`・`thaw`・`lend`・`copy` | §4.3 |
| 変換 | `convert(src, dst)`・`quantize`・`dequantize`・`toList`・`toUArray`・`byteAt` | 種類の間の一括の変換 (§6)。`byteAt` は生のバイト (配置の試験) |
| 切り出し | `slice`・`mat`・`row` | §4.4 |
| カーネル | `dot`・`axpy`・`scale`・`add`・`mul`・`gemv`・`gemm`・`rmsnorm`・`softmax`・`ropeCache`・`rope` | §7 |
| FFI | `addr`・`touch`・`store`・`load` | C のメモリとの受け渡し (`UArray` の `primUArrayAddr` などと同じ。GPU への転送用) |
| 情報 | `kernelPath` | 使っているカーネルの版 (`scalar`・`avx2`・`neon`)。計測の報告用 |

- カーネルの API の細部 (U4 で決め、U4b が BUG-0300 の prim とともに入れた): 種類は型で決める (`dot`・`gemv`・`gemm` などは `F32`、`dotQ`・`gemvQ` は `QuantElem q` の重みと `Q8_0` の活性)。
  名前の末尾が `At` のもの (`axpyAt`・`scaleAt`・`addAt`・`mulAt`・`softmaxAt`・`rmsnormAt`・`ropeCacheAt`・`ropeAt`) は入力を `Slice` で受け取り、出力の一意な配列に先頭 (`yoff`) から書く。付かないもの (`axpy` など) は配列全体で、長さが出力と違えば `ShapeMismatch`。`gemv` は出力の先頭、`gemm` は出力の先頭と行の間隔 (`coff`・`ldc`) を取る。
  どれも先にライブラリで `Int` の算術で形と範囲を確かめ (§5.5)、誤りなら出力を変えずに `Failed` で返し、`dot` は `Result DenseError Float` を返す。
  末尾が `OrFail` のものはランタイムの検査 (§8.3) に任せ、誤りで `dense: …` の実行時の誤りになる。ただし、ランタイムに見えない 2 つの切り出しの長さの違いだけは、ライブラリが同じ文 (`dense: shape mismatch`) で止める。

## 5. 記憶域 (ADR-367)

### 5.1 オブジェクトの配置

新しいオブジェクトの種類 `DENSE` (kind 12) を足す。

```text
 0        4        6      7      8
 +--------+--------+------+------+
 | rc:i32 | tag    | nptr | kind |   tag = 要素の種類の番号 (§4.1)、nptr = 0 か 1、kind = DENSE
 +--------+--------+------+------+
 8   語 0: 要素数 n
 16  語 1: データのアドレス
 24  語 2: データのバイト数
 32  語 3: 持ち主 (nptr = 1 のとき。記憶域を持つオブジェクトへの参照。nptr = 0 なら 0)
 40  詰め物 (0〜56 バイト)
 ..  データ (64 バイト境界から、データのバイト数だけ)
```

- `tag` の 16 ビットに種類の番号を置く。`DENSE` は構築子ではないので、`tag` はほかに使わない。
- 種類の番号 12 は、解放の連結 (`pack`) の 4 ビットに収まる。
- 語 3 は `nptr` が数える参照の欄である。`ptr_fields` は `DENSE` で `(3, nptr)` を返し、`no_ptr_fields` は `DENSE` を `nptr` で判定する種類に入れる。解放・循環の回収 (`cycles.rs`)・debug ランタイムの漏れの報告は、ほかの種類と同じ道を通る。
- データのアドレスを語に持つので、データの位置はオブジェクトの位置から計算しない。外部の記憶域 (§5.3) も同じ読み方になる。

### 5.2 確保

- 大きさは `40 + 56 + データのバイト数` を 8 の倍数に切り上げたもの。データのアドレスは `align_up(オブジェクト + 40, 64)`。オブジェクトは 8 バイト境界なので、詰め物は 56 バイト以下で収まる。
  大きさが `isize::MAX` を超えたら `TooLarge` (§5.5)。
- この計算は確保した位置から行うので、どのアロケータでも同じ (小さなオブジェクトの領域・`calloc`・debug ランタイムの接頭辞つきの `malloc`)。64 バイト境界の確保の関数 (`posix_memalign`・`_aligned_malloc`) は使わない。Windows の `_aligned_malloc` は `_aligned_free` で解放する必要があり、`dealloc` の `free` と合わない。
- 256 バイト以下 (データ 160 バイト以下) は、ほかのオブジェクトと同じスレッドごとのフリーリストから取る。大きいものは `alloc_zeroed` (`calloc`) で取り、最初に使うときにページが触れられる (FEAT-0068)。2 MiB 以上は透過的な巨大ページを勧める (`advise_huge`、FEAT-1011)。
- 作った配列は 0 で埋まっている (`calloc` と、小さいものは書き込み)。
- 空の配列 (n = 0) も同じ式で、96 バイト (`40 + 56`) のオブジェクトを 1 つ確保する (U2 で決めた。式を 1 つにする)。データのアドレスもほかの配列と同じく `align_up(オブジェクト + 40, 64)` で、オブジェクトの中の 64 バイト境界を指す。データのバイト数が 0 なので、そこは読み書きしない。
- 確保の数は、ランタイムと MIR インタプリタで同じに数える。配列 1 つで 1 回、写しで 1 回。`array_copies` に数えるのは、`cirka_dense_unique` が書けない配列を写したときだけ (`bytes_unique` と同じ)。明示の写し (`cirka_dense_copy`) は数えない。

### 5.3 解放と外部の記憶域

- `nptr = 0` (記憶域がオブジェクトの中) なら、解放は `dealloc` だけ。カーネルは参照しない。
- `nptr = 1` (外部の記憶域) なら、データは語 3 の持ち主が持つ。配列が死ぬと持ち主の参照が 1 つ減り、持ち主が死ぬと持ち主の後始末が記憶域を返す。
- Phase 6 の GGUF の重みは、`cirka_os_map_file` (05-runtime.md §11.4) が返す写像のオブジェクト (kind `FOREIGN`、後始末は `munmap`) を持ち主にし、データのアドレスを写像の中のテンソルの位置にする。そのための関数 (`cirka_dense_wrap`、仮の名前) は Phase 6 で足す。Windows・macOS の写像は OS 層の担当である。
- 外部の記憶域の配列は書き込めない (§5.4)。写像は読み取り専用 (`MAP_PRIVATE`) で、ほかの配列と記憶域を分け合うこともある。
- 退けた案: 外部の記憶域の後始末の関数を `DENSE` 自身に持たせる (`FOREIGN` と同じ形)。持ち主を参照にすれば、既存の写像のオブジェクトと解放の道をそのまま使える。

### 5.4 一意性と写し

- その場で書けるのは、参照数が 1 で `nptr = 0` のオブジェクトだけ。
- 書き込みとその場のカーネルの前に、lowering は「書けるならそのまま、でなければ写す」を置く。これは引数を **消費する** 1 つの外部関数 `cirka_dense_unique` で、検査と所有の移動を分けない (`UArray` の `bytes_unique` が引数を消費するのと同じ。§8.1)。写しはいつも記憶域を中に持つ新しいオブジェクトになる。
- だから、その場のカーネルの出力は、ほかの値と記憶域を分け合わない (§8.3 の重なりの保証)。

### 5.5 大きさの検査と桁あふれ

- 要素数は 0 以上。量子化した種類は 32 の倍数。
- データのバイト数は `要素数 ÷ 単位の要素数 × 単位のバイト数` を検査つきの掛け算 (`checked_mul`) で求める。確保の大きさ (`+ 96`) も検査つきの足し算で、`isize::MAX` を超えたら `TooLarge`。
- 行列は `行数 × 行の間隔`、`先頭 + (行数 − 1) × 行の間隔 + 列数` を検査つきで求め、配列の長さと比べる。行の間隔は列数以上。
- 切り出しは `先頭 + 長さ` を検査つきで求める。
- ライブラリは同じ検査を `Int` の算術で先に行い、誤りの値にする (§4.5)。`Int` の算術は桁あふれで循環するので、ライブラリは掛け算の前に `n ≤ maxBound / m` を確かめる。
- 確保そのものの失敗 (メモリ不足) は、ほかのオブジェクトと同じく `out of memory` で終わる (終了コード 2)。

## 6. 数値の形式 (ADR-368)

### 6.1 f16 と bf16

- f32 → f16: 最近接偶数に丸める。65520 以上の大きさは無限大。f16 の非正規化数の範囲も正しく丸める (2^-25 ちょうどは 0、少しでも大きければ 0x0001)。NaN は NaN のまま (符号を保ち、quiet ビットを立て、仮数の上位 10 ビットを残す。F16C の `vcvtps2ph` と同じ)。
- f16 → f32: 正確 (非正規化数を含む)。
- f32 → bf16: 最近接偶数 (`(u + 0x7fff + ((u >> 16) & 1)) >> 16`)。NaN は `(u >> 16) | 0x40`。非正規化数も同じ式で丸める (0 にしない)。GGML の古い版は bf16 の非正規化数を 0 にしたが、重みの読み込みは bf16 → f32 (16 ビットのずらし) だけなので影響しない。
- bf16 → f32: 正確。
- 一括の変換の F16C の経路 (`vcvtps2ph` の丸めの指定は最近接偶数、`vcvtph2ps`) は、スカラーの経路とビット単位で同じ結果を出す。NaN の仮数の扱いも同じにし、試験で確かめる (§9.1)。

### 6.2 `Float`・`Int` との変換

- `Float` (f64) → f32・f16・bf16: f64 から直に最近接偶数に丸める (f32 を経由しない。二重の丸めを避ける)。
- f32・f16・bf16・量子化した要素 → `Float`: 正確 (量子化した要素は `(q − 8) × d` か `q × d` を f32 で計算した値)。
- `Int` → `I8`・`U8`・`I32`: 下位のビットを取る (2 の補数で循環する。Rust の `as` と C の変換と同じ)。範囲を確かめる版 (`writeChecked`、`Maybe` を返す) も置く。
- `I8`・`U8`・`I32` → `Int`: 符号拡張 (`U8` はゼロ拡張)。
- 一括の変換 `convert` (§7.1) の `F32` → `I8`・`U8`・`I32`: 0 への切り捨て、範囲の外は端の値に飽和、NaN は 0 (Rust の `as` と同じ)。`I8`・`U8`・`I32` → `F32`: 正確 (`I32` は 2²⁴ を超えると最近接偶数)。`Float` からの書き込み (`Int` の下位ビット) とは別である。

### 6.3 量子化したブロック

GGML (`ggml-common.h`・`ggml-quants.c`) と同じ配置と算法にする。どちらも 32 要素で 1 ブロック、尺度 `d` は f16 (リトルエンディアン)。

```text
block_q4_0 (18 バイト): d: f16 | qs[16]: u8   要素 j (0 ≤ j < 16) は qs[j] の下位 4 ビット、要素 j + 16 は上位 4 ビット
                        値 = (q − 8) × d
block_q8_0 (34 バイト): d: f16 | qs[32]: i8   値 = q × d
```

量子化は GGML の参照の実装 (`quantize_row_q4_0_ref`・`quantize_row_q8_0_ref`) と同じ:

- Q4_0: ブロックで絶対値の最大の要素 `max` (同じ絶対値なら先のもの: `amax < |v|` で更新) を探す。`d = max / −8`、`id = d ≠ 0 ? 1/d : 0`。尺度は `f16(d)`。各要素は `min(15, trunc_to_i8(v × id + 8.5))` (C の `(int8_t)` の変換は 0 への切り捨て)。
- Q8_0: `amax = max |v|`、`d = amax / 127`、`id = d ≠ 0 ? 1/d : 0`。尺度は `f16(d)`。各要素は `roundf(v × id)` (半分は 0 から遠い方へ)。
- 量子化の値は f32 の `d` で計算し、格納する尺度だけを f16 にする (GGML と同じ)。
- `roundf` は、SIMD の経路でも同じ丸めにする。`t = trunc(v)` を取り、`|v − t| ≥ 0.5` なら `t + sign(v)` (`v − t` は正確なので境目を誤らない)。`v + 0.5` を切り捨てる書き方は 0.49999997 を 1 にするので使わない。SIMD の量子化はスカラーとバイト単位で同じ結果を出す。
- 量子化の入力の NaN・無限大は、GGML と同じ式をそのまま通す (結果の値は定めないが、パニックせず、範囲の外のバイトは書かない)。

**手で導いた例** (試験の固定の入力に使う):

- Q4_0、`v_j = j − 16` (j = 0..31): `max = −16`、`d = 2`、`id = 0.5`、`f16(2) = 0x4000`。
  前半の要素 j は `trunc((j − 16)/2 + 8.5) = (j + 1) >> 1`、後半は `min(15, 8 + ((j + 1) >> 1))`。
  バイト列は `00 40 80 91 91 A2 A2 B3 B3 C4 C4 D5 D5 E6 E6 F7 F7 F8`。
- Q8_0、`v = [−127, 0.5, 1.5, 2.5, −0.5, −1.5, −2.5, 0.49999997, 126.5, 0 × 23]`: `amax = 127`、`d = 1`、`f16(1) = 0x3C00`。
  バイト列は `00 3C 81 01 02 03 FF FE FD 00 7F` の後に `00` が 23 個。

### 6.4 バイト互換の確かめ方

Docker のイメージに GGML は入れない。次の 3 つで確かめる。

1. **手で導いた固定の入力と期待のバイト列** (§6.3 の例と、尺度が 2 の冪で値が正確になる入力をいくつか)。ランタイムの単体試験と v2 の実行テスト (`byteAt` で出力) の両方に置く。
2. **独立な参照の実装**: `cirka-kernels` の単体試験に、GGML の C の参照の実装を 1 行ずつ写した Rust の関数 (製品のコードとは別に書く) を置き、固定の種の乱数の入力 (正規分布・一様分布・0 を含むブロック・同じ絶対値の正負) でバイト列が一致することを確かめる。
3. **f16 の変換の全数の試験** (§9.1)。尺度の丸めの誤りはバイト列の違いになって見える。

Phase 6 で実際の GGUF のファイルを読むときに、llama.cpp の出力との比較を加える (§13)。

## 7. カーネル (ADR-368)

### 7.1 一覧と意味

x・y・w は切り出し (配列・先頭・長さ)、A・B・C は行列 (行優先、行の間隔つき)。種類は f32 だけのものと、量子化を受け付けるものがある。

| カーネル | 意味 | 種類 | 足し合わせの扱い (§7.2) |
|---|---|---|---|
| `dot(x, y)` | Σ xᵢyᵢ を `Float` で返す | F32·F32、Q4_0·Q8_0、Q8_0·Q8_0 | F32 は FMA で許す誤差。量子化は §7.5 |
| `axpy(α, x, y)` | yᵢ ← yᵢ + α·xᵢ (y はその場) | F32 | FMA を使わない。ビット単位で一致 |
| `scale(α, x, y)` | yᵢ ← α·xᵢ | F32 | 一致 |
| `add(x, y)`・`mul(x, y)` | yᵢ ← yᵢ + xᵢ、yᵢ ← yᵢ·xᵢ | F32 | 一致 |
| `gemv(trans, α, A, x, β, y)` | y ← α·op(A)x + β·y。β = 0 なら y を読まない | A は F32・Q4_0・Q8_0。A が量子化なら x は Q8_0 | 行ごとの `dot` と同じ |
| `gemm(ta, tb, α, A, B, β, C)` | C ← α·op(A)op(B) + β·C (m×k と k×n)。β = 0 なら C を読まない | F32 | §7.4 |
| `quantize(x, y)`・`dequantize(x, y)` | F32 → Q4_0/Q8_0、Q4_0/Q8_0 → F32 | | 一致 (§6.3) |
| `convert(x, y)` | F32・F16・BF16 の間、I8・U8・I32 と F32 の間 | | 一致 |
| `rmsnorm(x, w, ε, y)` | yᵢ ← (xᵢ·s)·wᵢ、s = 1/sqrtf(mean + ε)、mean = f32(Σxᵢ² / n) | F32 | Σ は f64。一致 |
| `softmax(x, y)` | m = max xᵢ、eᵢ = exp(xᵢ − m)、yᵢ ← eᵢ · f32(1/Σeᵢ) | F32 | Σ は f64、exp は自前 (§7.6)。一致 |
| `ropeCache(pos, d, base, cs)` | cs[2i] = cos θᵢ、cs[2i+1] = sin θᵢ (GGML の通常の形の θ) | F32 | libm を使う (§7.6) |
| `rope(cs, y)` | (y₂ᵢ, y₂ᵢ₊₁) ← (y₂ᵢc − y₂ᵢ₊₁s, y₂ᵢs + y₂ᵢ₊₁c) | F32 | FMA を使わない。一致 |

- `rmsnorm` と `softmax` の式は GGML (`ggml_compute_forward_rms_norm` と、その後の `ggml_mul`、`ggml_vec_soft_max_f32`) と同じ形にする。GGML の Σ は `ggml_float` (f64) である。
- `softmax` の入力に NaN か +∞ があれば、出力はすべて NaN (+∞ − m が NaN)。入力がすべて −∞ でも、出力はすべて NaN (−∞ − (−∞) が NaN)。
- 長さ 0 の入力は何もしない (`dot` は 0)。
- `gemv` の A が量子化なら、転置 (`trans`) は受け付けない (`WrongElem`)。行は 32 の倍数の列数で始まる (`cols`・`lda` が 32 の倍数)。転置した F32 の和は、行 i を §7.2 の部分和 `i mod 16` に足す。

### 7.2 足し合わせの順序

結果をスカラー・AVX2・NEON・インタプリタで比べられるように、足し合わせの順序をカーネルの定義に含める。

- **正準の 16 本の部分和**: 長い和 (f32 の `dot`・`gemv` の行、f64 の `rmsnorm`・`softmax` の Σ) は、要素 i を部分和 `i mod 16` に足し、最後に `s[k] += s[k + 8]` (k < 8)、`s[k] += s[k + 4]` (k < 4)、`s[k] += s[k + 2]`、`s[0] += s[1]` の順でまとめる。AVX2 は 8 レーンのレジスタ 2 本、NEON は 4 レーンのレジスタ 4 本で、どちらもこの対応になる。端数の要素も同じ部分和に足す (掛け算と足し算を分けて)。
- **FMA**: 計算の量で決まるカーネル (`dot`・`gemv`・`gemm`・量子化の内積) の SIMD の経路は FMA を使う。スカラーの経路は掛け算と足し算を分ける (`no_std` で FMA の関数がなく、ない CPU もある)。違いは掛け算の丸めの分だけで、§7.3 の誤差に収まる。
- **ビット単位で一致するもの**: それ以外 (`axpy`・`scale`・`add`・`mul`・`rope`・変換・量子化・復元・`rmsnorm`・`softmax`) は、どの経路も同じ演算を同じ順に行う。`axpy` はメモリの速さで決まるので FMA の得がない。`rmsnorm` の xᵢ² は f64 で正確なので、FMA でも結果は同じになる。

### 7.3 許す誤差

u = 2⁻²⁴ (f32 の丸めの単位)、γₘ = m·u / (1 − m·u)。SIMD とスカラーの差 |Δ| に次の上限を置く。どちらの経路も真の値から γ の誤差の範囲にあるので、差はその 2 倍で抑えられる (FMA は掛け算の丸めを 1 つ省くだけで、上限を大きくしない)。

| カーネル | 上限 |
|---|---|
| `dot` (F32、長さ n) | 2·γₘ·Σ|xᵢyᵢ| + n·2⁻¹⁴⁹、m = ⌈n/16⌉ + 5 (部分和の長さ + まとめの 4 段 + 掛け算) |
| `gemv` の各行 | 同じ式で n = 列数。β·y の項の分 γ に 2 を足す |
| `gemm` の各要素 | 2·γₘ·(|α|·Σₖ|aᵢₖbₖⱼ| + |β·cᵢⱼ|) + k·2⁻¹⁴⁹、m = k + 2⌈k/KC⌉ + 2 |
| Q4_0·Q8_0、Q8_0·Q8_0 (ブロック数 nb) | 2·γₘ·Σ_b |dx_b·dy_b|·Σⱼ|qxⱼqyⱼ| + nb·2⁻¹⁴⁹、m = nb + 3 |

- 試験は、この上限を同じ入力から計算して比べる (固定の値の許容幅を使わない)。上限は f64 で計算する。
- インタプリタとネイティブのスカラーの経路は同じコード (§8.7) なので、上限ではなくビット単位で比べる。
- **有限でない値** (U5 のレビューで決めた): 上の上限は、入力がすべて有限で、途中の値 (積・部分和) があふれないときだけ成り立つ。そうでないとき (無限大・NaN の入力、量子化の尺度が無限大か NaN のブロック、積が f32 であふれる入力) の結果は有限でないことがあり、経路によって違ってよい。たとえば尺度が無限大のブロックは、スカラーではブロックの和 × ∞ で ±∞ になるが、AVX2 は 8 レーンの和をそれぞれ掛けるので、和が 0 のレーン (0·∞) や符号の違うレーンがあれば NaN になる。この違いを消すためにブロックごとの分岐は足さない。どの場合もパニックせず、出力の範囲の外は書かない (試験 `non_finite_inputs_stay_inside_their_ranges`)。
- 「ビット単位で一致」は、NaN の中身 (仮数の payload と符号) を除く。NaN どうしは一致とみなし、NaN と数は一致しない。

### 7.4 `sgemm`

- 算法は BLIS の形: C を NC 列ずつ、k を KC ずつ、A を MC 行ずつに区切り、B の KC×NC の区画を NR 列の帯に、A の MC×KC の区画を MR 行の帯に詰め直し (端は 0 で埋める)、MR×NR のマイクロカーネルで C の小区画を計算する。転置 (`ta`・`tb`) は詰め直しが吸収する。
- 大きさ: AVX2 は MR×NR = 6×16 (アキュムレータ 12 本・B の読み込み 2 本・A の放送 1 本で 16 本のレジスタに収まる)、NEON は 8×12 (32 本のうち 24 本)。KC = 256 (B の帯 256×16×4 = 16 KiB が L1 に入る)、MC = 168 (A の区画 168 KiB が L2 に入る)、NC = 4080 (L3)。MC と NC は性能だけに効き、実装の単位で計測して変えてよい。
- **KC は定義の一部** (結果の丸めが変わる) なので、どの経路も 256 にする。要素ごとの意味: k を 256 ずつの区画 b に分け、区画の中は k の順に足した sᵦ (0 から)。最初の区画で cᵢⱼ ← α·s₀ + β·cᵢⱼ (β = 0 なら α·s₀)、以降の区画で cᵢⱼ ← cᵢⱼ + α·sᵦ。スカラーの参照の実装もこの順に計算する。
- k = 0 のときは cᵢⱼ ← β·cᵢⱼ (β = 0 なら 0) とする。
- 端の小区画 (行・列が MR・NR に満たない) は、一時の小区画に計算してから必要な分だけ C に書く。
- U5 で決めた細部: マイクロカーネルは区画 b ごとに sᵦ をレジスタに作り、C の小区画をその場で更新する (最初の区画で α·sᵦ + β·c、以降で c + α·sᵦ。掛け算と足し算は分ける)。作業領域は `calloc` で取り (0 で埋まり、64 バイト境界に合わせて使う)、大きさは min(m, MC) を MR に、min(n, NC) を NR に切り上げたものと min(k, KC) の積。m・n・k のどれかが 0 なら、スカラーの経路が §7.4 の定義どおりに処理する。
- 詰め直しの作業領域は呼び出しごとにランタイムの中で確保し、返る前に解放する (オブジェクトではないので漏れの検査の数に入らない。確保に失敗したら `out of memory`)。小さい行列 (m・n・k のどれかが 16 未満など) は詰め直さない経路を使ってよいが、上の定義の順序は守る。

### 7.5 量子化の内積

- 活性 (x) は先に Q8_0 に量子化する (`quantize`、§6.3。スカラーと SIMD でバイト単位で同じ)。重みは Q4_0 か Q8_0。
- スカラーの参照: ブロックごとの整数の和 S_b (Q4_0 は `((qs[j] & 15) − 8)·y[j] + ((qs[j] >> 4) − 8)·y[j + 16]`、Q8_0 は `x[j]·y[j]`) を i32 で正確に計算し、`f32(S_b) · (dx_b · dy_b)` をブロックの順に足す。GGML の `ggml_vec_dot_q4_0_q8_0`・`ggml_vec_dot_q8_0_q8_0` の汎用の版と同じ量を計算する。
- **値の範囲**: 量子化 (§6.3) は −128 を作らないが、`fromBytes` や Phase 6 の GGUF の読み込みは任意のバイトを受け付けるので、Q8_0 の値は i8 の全範囲 (−128〜127) をとりうる。スカラーの参照は i32 で計算するので、どの値でも正確である。SIMD の経路も、どのバイトでも同じ整数の和を出す。
- **AVX2 の経路は i16 に広げて掛ける**: 8 ビットの値を `vpmovsxbw` で i16 に符号拡張し (Q4_0 は 4 ビットを取り出して 8 を引いた後)、`vpmaddwd` で隣り合う 2 つの積を i32 に足す。積の大きさは最大 128·128 = 16384、2 つの和は最大 32768 で、i32 に正確に収まる (1 ブロックの和も最大 32·16384)。i32 の 8 レーンを `vcvtdq2ps` で f32 にし、尺度の積を FMA で 8 レーンのアキュムレータへ足す。
- GGML の AVX2 の形 (`vpsignb` で符号を移してから `vpmaddubsw`) は既定にしない。y = −128 で x が負のとき、符号を移した −(−128) が i8 では −128 に戻り、積の符号が逆になる。`vpmaddubsw` の i16 への飽和もありうる。量子化が作る値だけなら正しいが、任意のバイトでは参照と一致しない。
- 速い経路 (任意): ブロックの Q8_0 の値 (Q8_0·Q8_0 では両方のブロック) に −128 がないことを `vpcmpeqb` と `vpmovmskb` で確かめたブロックだけ、`vpsignb` と `vpmaddubsw` の形を使ってよい。|x| ≤ 127 かつ |y| ≤ 127 なら符号の移しは正しく、2·127·127 = 32258 で飽和しない (Q4_0 は |x| ≤ 8)。整数の和は同じなので、意味は変わらない。U5 で計測し、速いときだけ入れる。
  - U5 の結果: 入れていない (U5 の作業環境ではビルドも計測もしない)。U7 の計測 (`q4gemv`) で基準を下回ったら、この速い経路を足す。
- U5 で決めた細部: ブロックごとに 8 レーンの整数の和 (各レーンは最大 4·16384 = 65536 で f32 に正確) を f32 にし、dx·dy (f16 の 2 つの積は f32 で正確) を掛けて FMA で 8 レーンのアキュムレータに足し、最後にレーンを 3 回の足し算でまとめる。1 つの積が通る丸めは nb + 3 回以下で、§7.3 の m = nb + 3 に収まる。
- NEON は `vmull_s8` (i8 × i8 → i16。(−128)·(−128) = 16384 も正確) と `vpadalq_s16` (i32 へ) で、もともと広げて計算する (dotprod 命令は使わない。§8.5)。NEON も §9.2 の −128 の試験を通す。
- 整数の部分はどの経路もどのバイトでも正確なので、差は浮動小数点の足し合わせだけで、§7.3 の上限に収まる。

### 7.6 `exp`・`sqrt`・`sin`・`cos`

- `softmax` の `exp` は `cirka-kernels` に自前で持つ (Cephes の `expf` の形: 2 段の Cody–Waite の範囲の縮小、6 次の多項式、2 の冪の掛け算。非正規化数の結果は 2 段に分けて掛ける。x > 88.72283935546875 は +∞、x < −103.972084 は 0)。FMA を使わず、SIMD とスカラーは同じ演算を同じ順に行うので、結果はビット単位で一致する。誤差は 2 ulp 程度にし、試験で f64 の `exp` と比べて確かめる。
  libm の `expf` を使わない理由: OS (glibc・macOS・Windows) で結果が違い、`.stdout` の期待を OS ごとに持つことになる。
- `rmsnorm` の `sqrtf` は、呼ぶ側 (ランタイム・インタプリタ) が関数を渡す (`cirka-kernels` は `no_std` で平方根の関数を持たない)。ランタイムは x86_64 の `sqrtss`・arm64 の `fsqrt` (どちらも IEEE の正しい丸め)、インタプリタは `f32::sqrt`。正しく丸めた平方根は 1 つに決まるので、結果は一致する。
- `ropeCache` は GGML の `ggml_rope_cache_init` の通常の形 (YaRN なし: ext_factor = 0、attn_factor = 1、freq_scale = 1) と同じく f32 で、θ_scale = powf(base, −2/d)、θ₀ = pos、θᵢ₊₁ = θᵢ·θ_scale、cosf・sinf を計算する。powf・cosf・sinf は呼ぶ側が渡す (ランタイムは C の libm、インタプリタは `f32` のメソッド。Linux ではどちらも glibc の libm)。OS で結果が変わりうるので、`ropeCache` の結果は試験で許容幅つきで比べる。`rope` 自体は一致する。

## 8. ABI と振り分け (ADR-369)

### 8.1 コンパイラの中の流れ

`Dense` は、`MVar`・`Chan`・`Handle` と同じく、Core では箱の値 (`Any`) にし、操作はランタイムの関数の呼び出し (`extern`) にする。

- **CirkaLang の prim 表** (`crates/cirkalang-elab/src/tt.rs`): 型 `Dense` と `primDense*` の prim を足す。`is_type` に `Dense`。variance は既定の `Inv`。
- **lowering** (`crates/cirkalang-lower/src/lib.rs`): 型 `Dense _` は `c::Type::Any`。各 prim は `skeleton` で引数の箱を外し (`I#`・`F#`)、`c::Expr::Extern("cirka_dense_…")` を呼ぶ。その場で書く prim は `UArray` の `uarr_write` と同じ形:

  ```text
  (let! (b Any (extern cirka_dense_unique u))      ; u を消費する。書けるならそのまま、でなければ写す
    (let! (r Int# (extern cirka_dense_axpy alpha x xoff b yoff n))
      b))
  ```

  `thaw` (`primDenseThaw`) も同じ `cirka_dense_unique` の呼び出しになる。`extern` の宣言は `support.core` ではなく `crates/cirkalang-lower/src/dense.core` に置き、lowering はプログラムが呼んだ関数の宣言だけをプログラムに足す (U3 で決めた。Core の `extern` の宣言は使われなくても LLVM IR の `declare` になるので、`support.core` に置くと全プログラムの IR が変わる。§8.8)。
- **消費する外部関数** (`crates/cirka-mir/src/lower.rs`): Core → MIR は今、外部関数のポインタの引数を `Callback` 以外すべて借用 (`Own::Borrowed`) にする。ここに、引数を消費するランタイムの関数の表 `CONSUMING_EXTERNS` (`cirka_dense_unique` の引数 0) を足し、その引数を `Own::Owned` にする。名前は共通基盤のランタイムの関数の名前で、フロントエンドに依存しない (`ww.rs` の表と同じ)。
  - Perceus (`perceus.rs` の `rhs_uses`) は外部関数の引数の所有を `Sigs::externs` から読み、消費の使用が最後の使用でなければ、その直前に `dup` を置く (基本演算の `consumes` と同じ扱い)。MIR 検証器 (`verify.rs`) も外部関数の `Own` で所有を確かめ、借用推論 (`borrow.rs`) は消費される仮引数を owned にする。所有の引数の外部関数はすでに `Callback` が使っているので、MIR・Perceus・検証器・コード生成に新しい仕組みは要らない。
  - ランタイムの `cirka_dense_unique(o)` は `o` の参照を 1 つ受け取る。参照数 1 で `nptr = 0` なら `o` をそのまま返し (参照が結果に移る)、そうでなければ写しを作り、`o` を `cirka_drop` して写しを返す (`bytes::resize` と同じ形)。MIR インタプリタも同じにする (写したら元の参照を 1 つ減らす)。
- **健全である理由**: 最終の MIR で `x` が `cirka_dense_unique(x)` の後にも使われるなら (後の読み出し・合流の先へ渡す・閉包の捕捉)、その呼び出しは最後の使用ではないので、Perceus は呼び出しの **前に** `dup` を置き、ランタイムは参照数 2 以上を見て写す。後に使われないなら、呼び出しに渡る参照が `x` の最後の参照である。ほかの参照 (別の変数・フィールド・借用の持ち主) はどれも参照数に数えられているので、参照数 1 は、ほかに誰もこのオブジェクトを見られないことを意味する。検査と参照の受け取りが 1 つの演算なので、インライン化・別名の畳み込み・`dup` の置き場所によらない。`bytes_unique`・`array_unique` が `consumes = [0]` (`cirka-mir/src/ir.rs`) なのと同じ理由である。
- **退けた案: 借用する検査** (`case (extern cirka_dense_writable x) of 1 -> x; _ -> (extern cirka_dense_copy x)` を `support.core` の関数にする)。関数のままなら仮引数が owned になり、呼び出し側の `dup` が先に来るが、インライン化と別名の畳み込みの後は `let r = case writable(x) {1 → x; _ → copy x}; … axpy(r) …; read x` の形になりうる。`writable(x)` は借用なので、後の `read x` のための `dup` は、合流へ `x` を渡す消費の直前、つまり検査の **後** に置ける。検査は参照数 1 を見て、カーネルはその場で書き、後の `read x` が書き込みを見る (`thaw x` の後に元の `x` を使うプログラム)。§8.3 の重なりの検査は入力しか見ないので、後の読み出しは見えない。関数をインライン化させない印で防ぐ案も退ける (借用推論と特殊化の判断に依存する)。
- 退けた案: 消費する基本演算 `dense_unique` を Core・MIR に足す。コード生成の `unique` の速い経路は参照数だけを見るが、`Dense` では `nptr = 0` も見る必要があり、コード生成・Core の `uniq.rs`・MIR の `uniq.rs`・`bounds.rs` にも手が入る。外部関数の所有は既存の仕組みで表せる。
- **共通 Core** (`crates/cirka-core/src/ww.rs`): 読む関数 (`cirka_dense_len`・`get`・`byte`・`dot`・`writable`・`kernels` など) と、作る・写す関数 (`new`・`copy`・`unique`。`cirka_bytes_load` と同じ) を効果のない外部関数の表 `QUIET_EXTERNS` に、書く関数 (`set`・`convert`・`map`・`rmsnorm`・`rope`・`gemv`・`gemm`・`load` など) を `WRITE_EXTERNS` に足す (`cirka_bytes_index`・`cirka_bytes_copy` と同じ扱い。06-ir.md §1.8)。
- **MIR** (`crates/cirka-mir/src/ir.rs`): 誤りを保留にして返る関数 (§8.3) を `raising_extern` に足す。
- **コード生成と Core・MIR の型・基本演算は変えない** (MIR への lowering の外部関数の所有の表だけを足す)。新しい基本演算を足さないので、`Dense` を使わないプログラムの Core・MIR・LLVM IR は変わらない (§8.8)。
- 退けた案: Core に型 `Dense` と基本演算 (`dense_unique`・要素の読み書き) を足し、コード生成で要素の読み書きをインラインにする。要素の読み書きは速くなるが、Core・MIR・検証器・インタプリタ・コード生成・一意性の解析のすべてに手が入る。Phase 4 の重い処理はカーネルで行うので、呼び出しの費用 (数 ns) は効かない。Phase 5 の計測で要素の読み書きが効くと分かったら、後の作業で足す (§13)。
- 退けた案: ライブラリから `extern "C"` で生のアドレスを渡す (Linalg の形)。ランタイムは長さを知らないので範囲を確かめられず、メモリ安全がライブラリの正しさに依存する。

### 8.2 ランタイムの関数

名前は配列の働きで付け、フロントエンドの名前を含めない (不変の設計原則 6)。`Obj` は `DENSE` のオブジェクト (借用)、整数は `i64`、実数は `f64` (f32 に丸めて使う)。返り値の `i64` は 0 (誤りなら保留にして返る)。
先頭と長さは要素の数で数える。量子化した種類の範囲は、先頭も長さも 32 の倍数 (ブロックの境目) でなければならない。
誤りを保留にして返るときの返り値は、`i64` が 0、`f64` が 0.0、`Obj` が null (U2 で決めた)。

| 関数 | 内容 |
|---|---|
| `cirka_dense_new(code, n) -> Obj` | 0 で埋めた配列 (所有を返す) |
| `cirka_dense_len(o)`・`cirka_dense_bytes(o)`・`cirka_dense_code(o)` | 要素数・データのバイト数・種類の番号 |
| `cirka_dense_unique(o: 所有) -> Obj` | **引数を消費する** (§8.1)。参照数 1 かつ `nptr = 0` なら `o`、そうでなければ写し (元は解放) |
| `cirka_dense_copy(o) -> Obj` | 記憶域を中に持つ写し (`copy`) |
| `cirka_dense_writable(o) -> i64` | 参照数 1 かつ `nptr = 0` なら 1。試験と診断のためだけ (lowering は使わない。§8.1) |
| `cirka_dense_get_f(o, i) -> f64`・`cirka_dense_get_i(o, i) -> i64` | 要素の読み出し |
| `cirka_dense_set_f(o, i, x)`・`cirka_dense_set_i(o, i, x)` | 要素の書き込み (o は書ける配列) |
| `cirka_dense_byte(o, i) -> i64` | データのバイト i |
| `cirka_dense_from_bytes(code, s) -> Obj` | BYTES のバイト列から (長さは単位の倍数) |
| `cirka_dense_from_words(code, s, float) -> Obj`・`cirka_dense_to_words(o, float) -> BYTES` | `UArray` (BYTES の語) との変換。`float` が 0 でなければ語は `Float` (`F32`・`F16`・`BF16` へ。`to_words` は量子化した種類も復元して出す)、0 なら `Int` (`I8`・`U8`・`I32`)。ほかの組は `WrongElem` |
| `cirka_dense_convert(x, xoff, y, yoff, n)` | 種類の組で振り分ける一括の変換・量子化・復元 |
| `cirka_dense_map(op, alpha, x, xoff, y, yoff, n)` | `axpy`・`scale`・`add`・`mul`・`softmax` (op の番号 0〜4 で。ほかの番号は `WrongElem`) |
| `cirka_dense_rmsnorm(x, xoff, w, woff, y, yoff, n, eps)` | |
| `cirka_dense_rope_cache(cs, csoff, pos, d, base)`・`cirka_dense_rope(cs, csoff, y, yoff, n)` | `pos` は整数 (`i64`、f32 にして θ₀ に使う)、`base` は実数 |
| `cirka_dense_dot(x, xoff, y, yoff, n) -> f64` | 種類の組で振り分ける |
| `cirka_dense_gemv(trans, rows, cols, alpha, a, aoff, lda, x, xoff, beta, y, yoff)` | |
| `cirka_dense_gemm(ta, tb, m, n, k, alpha, a, aoff, lda, b, boff, ldb, beta, c, coff, ldc)` | |
| `cirka_dense_addr(o) -> i64`・`cirka_dense_touch(o)`・`cirka_dense_store(o, off, n, addr)`・`cirka_dense_load(o, off, n, addr)` | C のメモリとの受け渡し (`addr` は FFI の境界の生のアドレス。`UArray` の同名の関数と同じ扱い)。写すバイトがあるのに `addr` が 0 なら `OutOfBounds`。`load` の `o` は書ける配列 |
| `cirka_dense_kernels() -> i64` | 0 = スカラー、1 = AVX2、2 = NEON |

`crates/cirka-runtime/include/cirka_rt.h` に宣言を足す。

### 8.3 検査の場所と、出力の重なり

- **ランタイムの入口ですべてを確かめる**: 種類の組・要素数・先頭と長さ・行列の形 (§5.5 の桁あふれを含む)・量子化の長さ・出力が書けること。違えば `exception::fail_static` で誤りにする (`dense: out of bounds`・`dense: shape mismatch`・`dense: wrong element type`・`dense: too large`)。`cirka_bytes_copy` と同じく、中止の様式ではプログラムが終わり、アンワインドの様式では保留にして返る。Rust のパニックにはならない。
- 誤りの分け方 (U2 で決めた。`cirka-kernels` の `KernelError` の名前と文に合わせる):
  - `dense: bad length`: 長さが単位の倍数でない (量子化した種類で 32 の倍数でない範囲・`from_bytes` のバイト数・語の列が 8 の倍数でない)、`new` の負の要素数、`rope_cache`・`rope` の奇数の長さ。§4.5 の `BadLength` に当たる。
  - `dense: out of bounds`: 負の先頭・長さ・添字、範囲の外 (`先頭 + 長さ` は `checked_add`)、`store`・`load` の 0 のアドレス。
  - `dense: shape mismatch`: 行の間隔が列数より小さい、負の行数・列数・行の間隔。
  - `dense: wrong element type`: 種類の番号でない値、受け付けない種類 (の組)、`map` の知らない番号、`DENSE` でないオブジェクト。
  - `dense: too large`: 大きさの桁あふれ (`checked_mul`)、確保の大きさが `isize::MAX` を超える。
  - `dense: aliased output`: 出力が書けない (参照数が 1 でないか `nptr = 1`)、または出力の範囲が入力の範囲と重なる (下の O(1) の検査)。どちらも正しいコンパイラでは起きない。
- **検査の順序** (U3 で決めた。ランタイムとインタプリタで 1 つ): (1) オブジェクト (`DENSE` か。`from_bytes`・`from_words` はバイト列・`UArray` のオブジェクトを種類の番号より先に)、(2) `cirka_kernels::check` の関数 (アドレスの要らない検査のすべて: 種類と種類の組・`map` の番号・負の数・行列の形・量子化の 32 の倍数・先頭と長さの範囲。関数ごとに書いた順、おおむね種類 → 数と形 → 範囲で、範囲は引数の順)、(3) 出力が書けること、(4) 出力と入力の範囲の重なり、(5) `store`・`load` の C のアドレスが 0 でないこと。ランタイムの入口 (`dense/abi.rs`) と MIR インタプリタ (`cirka-mir/src/interp_dense.rs`) は同じ `check` の関数を同じ順に呼ぶので、誤りが 2 つ以上ある引数でも最初の誤りはどこでも同じになる (`tests/mir/run/dense_first_error.mir` が 2 つの誤りを持つ引数の組をインタプリタ・VM・ネイティブで確かめる)。オブジェクトの要る検査 (書けること・重なり) だけがランタイムに残る。
- 入口を通った後のカーネルの内側 (`cirka-kernels` の関数と SIMD の関数) は、検査済みのスライスを受け取り、検査をしない。
- **出力と入力の重なりは、所有の型と参照数で保証する**: その場のカーネルの出力は、直前の `cirka_dense_unique` (引数を消費する) で参照数 1・記憶域を中に持つことが確かめられている (§5.4、§8.1)。入力の値はそれぞれ数えられた参照 (借用は持ち主の参照が数える、04-memory-model.md §2.2) を通して届くので、出力と同じオブジェクトなら参照数は 2 以上になり、写しが作られている。外部の記憶域の配列は書けないので、記憶域の共有もない。
- そのうえで、ランタイムは出力のデータの範囲と各入力のデータの範囲が重ならないことを O(1) で確かめ、重なれば内部の誤り (`dense: aliased output`) にする。正しいコンパイラでは起きない (FFI の誤用か内部の誤りの検出)。費用はアドレスの比較 2 回で、カーネルの費用に比べて無視できる。

### 8.4 CPU の検出と振り分け

- x86_64 では、最初のカーネルの呼び出しで一度だけ調べる: `cpuid` の葉 1 (ECX: FMA bit 12・OSXSAVE bit 27・AVX bit 28・F16C bit 29)、葉 7 (EBX: AVX2 bit 5)、`xgetbv(0)` の XMM と YMM の状態 (bit 1 と 2)。すべてあれば AVX2 の経路。`core::arch` の関数で、`no_std` のまま書ける。
- 結果は `AtomicU8` に置く (0 = 未定、1 = スカラー、2 = AVX2、3 = NEON)。複数のスレッドが同時に調べても同じ値を書くだけ。起動の処理では調べない (§8.8)。
- 環境変数 `CIRKA_DENSE_KERNELS` (最初の呼び出しで一度だけ読む): `scalar` ならスカラーの経路に固定、空か `auto` なら検出。ほかの値は `auto` と同じ。`.env.sample` に用途とともに足す (実装の単位)。
- 振り分けは `#[target_feature(enable = "avx2,fma,f16c")]` の関数を、検出の結果を見てから呼ぶ (`unsafe` と `// SAFETY:` のコメント。ランタイムの中だけ)。
- U5 で決めた細部:
  - 判定は純粋な関数 (`dense/cpu.rs` の `choose_x86`) で、`cpuid` と XCR0 の生の値と `CIRKA_DENSE_KERNELS` の値を受け取る。葉 0 の最大の葉が 7 未満なら葉 7 を読まず、OSXSAVE (葉 1 ECX bit 27) がなければ `xgetbv` を実行しない (#UD になる)。どの値の組でも単体試験で確かめる (AVX2 のない CPU でもスカラーを選ぶこと)。
  - 振り分けの入口は `dense/mod.rs` の関数 (`convert`・`axpy`・…・`gemm`)。スカラーのカーネルと同じ引数と誤りを持ち、`dense/abi.rs` の入口は検査の後にこれを呼ぶ。`ropeCache` はいつもスカラー (libm が費用のほとんど)。
  - AVX2 の関数 (`dense/x86.rs`) は、スライスの長さを先に確かめ、足りなければ (誤りの引数なら) スカラーのカーネルに渡して同じ誤りを返す。ベクトルの読み書きは固定の長さの塊 (`as_chunks`) を通すので、ループの端数でも確かめた範囲の外に出ない。端数の要素はスカラーのカーネルを残りのバイトに呼ぶ。
  - 量子化は、NaN を含むブロックだけスカラーの関数で計算する (Q8_0 の `amax` は NaN の位置で値が変わる。どちらの経路もバイト単位で同じ)。
- AVX-512 は使わない (Phase 4 では計測の走者の対象外。§13)。

### 8.5 arm64 (NEON)

- arm64 では NEON は必ずあるので、検出せずに NEON の経路にする (`CIRKA_DENSE_KERNELS=scalar` で固定できるのは同じ)。
- Phase 4 は基本の NEON だけを使う。`sdot` (dotprod)・`i8mm`・`fp16` の算術は使わない (検出の方法が OS ごとに違う。§13)。
- macOS の arm64 のランタイムは、CI の `ci-cross: macos-runtime` のクロスビルドでコンパイルされる (§9.5)。実行は遠隔の Mac を使えるときだけ (`scripts/mac-run-tests.sh`)。

### 8.6 スレッド

Phase 4 のカーネルは、呼んだスレッドだけで動く。スレッドを作らず、ロックもない。どのスレッドから呼んでもよい (状態は検出の結果だけ)。
計測もスレッド 1 つで行う (§10)。複数のスレッドでの `gemm`・`gemv` は後の作業 (§13)。

### 8.7 インタプリタ (`--interp`・MIR インタプリタ) と `cirka-kernels`

同じ prim は `cirka run --interp` (VM) と MIR インタプリタでも動く。

- 新しいクレート `crates/cirka-kernels` (共通基盤、`#![no_std]`、確保なし、`unsafe` なし、依存なし) に、スカラーの経路をすべて置く: 種類の表・f16/bf16 の変換・量子化と復元・各カーネルのスカラーの参照 (§7 の順序どおり)・自前の `exp`。`cirka-bigint` (ADR-034) と同じく、ランタイムとインタプリタの両方が使う。
- `cirka-kernels` の関数は、配列を **バイト列のスライス** (要素の保存形式、リトルエンディアン) で受け取る。インタプリタの記憶域 (`Vec<u8>`) もランタイムの記憶域 (生のポインタから作ったスライス) も、整列も `unsafe` も要らずに同じ関数へ渡せる。長さは要素数で、スライスは必要な範囲より長くてよい (先頭だけを使う)。短ければ `KernelError::OutOfBounds` で、どの入力でもパニックしない。誤りの名前は §4.5 の `DenseError` に対応する。
- ランタイム (`crates/cirka-runtime/src/dense/`) は、オブジェクト・入口の検査・振り分け・SIMD の経路 (AVX2・NEON) を持つ。スカラーの経路と SIMD の端数の処理は `cirka-kernels` を呼ぶ。`unsafe` はランタイムの中だけにとどまる (AGENTS.md §8)。
- MIR インタプリタ (`crates/cirka-mir/src/interp.rs`) は、`DENSE` の種類 (`Payload::Dense { code, data: Vec<u8> }`) と `cirka_dense_*` の各関数を、`cirka_bytes_*` と同じく名前で実装し、計算は `cirka-kernels` を呼ぶ。VM は同じ `call_extern` を通る。インタプリタはいつもスカラーの経路である。
  - U3 で決めた細部: 実装は `crates/cirka-mir/src/interp_dense.rs` (`interp.rs` の子のモジュール)。外部の記憶域がないので、書けることは参照数 1 だけで決まる。オブジェクトの大きさ (確保の統計) はランタイムと同じ `round8(96 + データのバイト数)`、`cirka_dense_unique` は写したときだけ `array_copies` に数え、渡された参照を落とす (誤りのときも)。`rmsnorm` の平方根は `f32::sqrt` (正しく丸めるので `sqrtss` と同じ値)、`rope_cache` は `f32::powf`・`cos`・`sin` (同じ libm の `powf`・`cosf`・`sinf`)。`cirka_dense_kernels` は 0。
- だから、**インタプリタとネイティブのスカラーの経路は同じコードで、結果はビット単位で一致する**。ネイティブの SIMD の経路は §7.2 の「一致するもの」で一致し、FMA を使うカーネルだけ §7.3 の誤差の中で違う。
- 実行テストの比べ方 (§9.3): インタプリタ・VM・ネイティブ (debug・release) の標準出力を比べる既存の仕組みでは、FMA を使うカーネルの結果はプログラムの中で上限と比べた判定 (`ok`) だけを出す。ビット単位の比較は、ネイティブを `CIRKA_DENSE_KERNELS=scalar` で動かす専用の試験で行う。
- 退けた案: カーネル全体 (SIMD を含む) を 1 つのクレートに置き、インタプリタも SIMD の経路を使う。`unsafe` がランタイムの外に出る。インタプリタは速さより、参照の実装であることが大事である。

### 8.8 使わないプログラムにカーネルを入れない

- カーネルを参照するのは `cirka_dense_*` の入口だけにし、起動・解放 (`release_resources` を含む)・ほかのランタイムの関数からは参照しない。関数のポインタの静的な表も、入口の外に置かない。
- rustc は関数ごとの節を出し、リンカは参照されない節を捨てる (Linux の `--gc-sections`、macOS の `-dead_strip`、Windows の `/opt:ref`。07-backend.md §4)。ランタイムが 1 つのコード生成単位 (FEAT-1026) でも、節は関数ごとなので捨てられる。
- lowering は `Dense` の prim を使ったときだけ `cirka_dense_*` の `extern` を宣言する。Core の `extern` の宣言は使わなくても IR の `declare` になるので、宣言は `support.core` に置かず、`dense.core` から使った関数の分だけ足す (§8.1)。
- **確かめ方**:
  1. IR の同一性のゲート (`tests/ir_hashes.rs`、10-testing.md §6.2): 統合の前後で、既存の全プログラムの LLVM IR のハッシュが一致する (P4-5 の統合で行う。各単位も、`ir_hashes` を前の版と比べてよい)。
  2. 記号の試験 (新しい試験 `dense_not_linked_when_unused`、`tests/cirkalang.rs`): `Dense` を使わない v2 のプログラムをリリースのランタイムでネイティブにビルドし、`nm` の出力に `dense` を含む記号 (`cirka_dense_*` と、`cirka_kernels`・`dense` のモジュールの Rust の記号) がないことを確かめる。`Dense` を使うプログラムには `cirka_dense_new` があることも確かめる (試験自身の確認)。
  3. 実行ファイルの大きさ: 同じプログラムの大きさを P4-1 の前と後で計り、FEAT-0328 のメモに記録する (差が 0 であること。CI では記号の試験が判定する)。

### 8.9 Windows と macOS

- ランタイムは Windows (x86_64) と macOS (x86_64・arm64) のクロスビルドでもコンパイルが通るようにする。x86_64 の経路は 3 つの OS で同じ (`cpuid`・`xgetbv` は OS によらない)。`#[cfg(target_arch)]` で x86_64 と aarch64 を分け、どちらでもないターゲットはスカラーだけにする。
- 確保は `alloc_zeroed`・`dealloc` (OS 層) だけを使う (§5.2)。
- libm の関数 (`powf`・`sinf`・`cosf`) は、3 つの OS のリンクの行に `-lm` か C のランタイムの数学関数がすでにある (07-backend.md)。

## 9. テスト

### 9.1 `cirka-kernels` の単体試験

- f16: 全 65536 個の f16 → f32 → f16 が恒等 (NaN は §6.1 の正規化の後)。f32 → f16 は、下位 13 ビットが丸めの境目 (0・0x0FFF・0x1000・0x1001・0x1FFF) の f32 を上位 19 ビットのすべてについて (約 260 万個) 調べ、f64 で最も近い f16 を探す独立な参照 (偶数への丸めつき) と比べる。端の値: 65504 → 0x7BFF、65519.996 → 0x7BFF、65520 → 0x7C00、2⁻²⁴ → 0x0001、2⁻²⁵ → 0x0000、2⁻²⁵ の次の f32 → 0x0001、−0 → 0x8000、±∞、NaN の仮数。
- bf16: 同じ方法と、1 + 2⁻⁸ → 0x3F80、1 + 3·2⁻⁸ → 0x3F82、f32 の最大値 → 0x7F80 (無限大)。
- 量子化: §6.3 の手で導いた例、GGML の参照の写し (§6.4) との乱数の比較、同じ絶対値の正負・すべて 0 のブロック・非正規化数。
- `Float` からの丸め (f64 → f32・f16・bf16 の直の丸め) の境目。
- 各カーネルのスカラーの参照を、f64 で計算した素朴な値と §7.3 の式で比べる。`exp` は [−104, 89] の標本で f64 の `exp` と比べ、誤差の ulp を確かめる。

### 9.2 ランタイムの単体試験 (`crates/cirka-runtime/src/dense/tests.rs`)

- オブジェクト: 多くの長さ (0・1・31・32・160・161・2 MiB を超えるもの) でデータのアドレスが 64 の倍数、両方のアロケータの方式で。写し・`writable`・解放・漏れ 0。
- 大きさの検査: 負の長さ・32 の倍数でない量子化・`n = 2⁶²` の桁あふれ・行列の形の桁あふれ・範囲の外の先頭で、誤りになりパニックしない。
- SIMD とスカラー: AVX2 が使える走者で、固定の種の乱数の入力・長さ 0〜67 と 127・128・129・1000・4099・先頭のずれ 1〜7 要素 (64 バイト境界でない入力)・端の値 (NaN・無限大・非正規化数・±0) で、§7.2 の「一致するもの」はビット単位、FMA のものは §7.3 の上限で比べる。`gemm` は転置の 4 通り・β = 0 (C に NaN を入れて読まないことを確かめる)・MR/NR/KC の端数の形 (1×1×1、7×17×257 など)。
- 量子化の内積の生のブロック: −128 を含むブロック (すべて −128・−128 と 127 の交互・x と y の両方・片方だけ・尺度が 1 で結果が正確になるもの) をバイト列から作り、AVX2 の経路 (速い経路があればそれも、−128 のあるブロックとないブロックを混ぜて) がスカラーの整数の和と一致することを確かめる。`cirka-kernels` の単体試験も、同じブロックでスカラーの参照を i64 の素朴な和と比べる。NEON の経路 (U6) も同じ試験を通す (遠隔の Mac で実行できるとき。クロスビルドではコンパイルまで)。
- `cirka_dense_unique`: 参照数 1・2 と `nptr = 1` のオブジェクトで、返す値・写しの数 (`array_copies`)・漏れ 0。
- 出力の重なりの検査 (`aliased output`)。
- 振り分け: `CIRKA_DENSE_KERNELS=scalar` の読み方 (値の解釈の関数を単体で試験する。`CIRKA_THP` の `thp_wanted` と同じ形)。

### 9.3 v2 の実行テスト (`tests/cirkalang/run/v010/`)

既存の `cirkalang_run` が、インタプリタ・VM・ネイティブ (debug・release) で `.stdout` を比べ、`CIRKA_LEAK_CHECK=1` で漏れ 0 を確かめる。

- `dense_basic`: 全種類の作成・読み書き・変換・`toList`・`fromUArray`/`toUArray`、端の値 (§9.1) の書き込みと読み出し、`I8`・`U8` の循環。
- `dense_quant`: §6.3 の例のバイト列 (`byteAt` で 16 進を出す)、量子化と復元の往復。
- `dense_kernels`: 全カーネル。一致するものは値をそのまま (`show` の f64)、FMA のものはプログラムの中で f64 の参照と §7.3 の上限を計算した判定を出す。
- `dense_errors`: 範囲の外・形の不一致・種類の違い・桁あふれ (`new (2^62)`)・32 の倍数でない量子化で、誤りの値 (`DenseError`) が出て、配列が失われない (`Failed` の配列を読む)。`orFail` の版の実行時の誤りは別のプログラム (`.exitcode` つき)。
- `dense_slice`: 切り出し・行列・`lend`。値の意味 (`lend` の中で持ち出した値に、後の書き込みが見えないこと) と漏れ 0 を確かめる。写さないことはランタイムの単体試験 (`array_copies` の数) で確かめる。
- `dense_ffi`: `addr`・`store`・`load` と C の補助 (`.c` の同居のファイル)。
- U4 で足したもの: `dense_slice` (切り出し・行列・行・`lend`・借用・`tryNew`・`tryWrite`)、`dense_thaw_failed` と `dense_thaw_out_of_range` (共有の `x` の `thaw` に範囲の外を書く。CirkaLang には FEAT-0302 まで `catch` がないので、`tryWrite` の形と、誤りで止まる形 (文は `dense_raw_write_reports_out_of_bounds` が確かめる) にした)、
  `tests/core/run/dense_unwind_copy`・`dense_unwind_kind` (Core の `prim catch` の中で `cirka_dense_unique` の写しに範囲の外と種類の誤りの書き込みをし、アンワインドで写しが 1 回だけ解放され、元の配列が変わらないこと)。カーネルの試験は BUG-0300 の後 (U4b)。
- `dense_alias` (一意性の健全性、§8.1): (1) `thaw x` の後に元の `x` を読む、(2) 同じ配列を 2 回 `thaw` して片方に書き、もう片方を読む、(3) `lend` の中で持ち出した値を、後の書き込みの後に読む。どれも元の値が見える。既存の `cirkalang_run` が -O0 と -O2、インタプリタ・VM・ネイティブで動かす。インライン化が起きるように、各場合を 1 つの関数の本体に直に書いたもの (補助の関数なし) と、小さな補助の関数を通すものの両方を置く。
- `tests/cirkalang/fail/dense/` (`COMPILED_FAIL_DIRS` に足す): 量子化した要素への `write`・`Float` の配列への `Int` の書き込みなどの型の誤り。

### 9.4 借用する検査の形の再現 (U3 の最初)

U3 は lowering を書く前に、MIR の試験 (`crates/cirka-mir/src/tests.rs`) で §8.1 の借用する検査の形が誤ることを確かめる。

- Core のテキストで、0 で埋めた配列 `x` について `(let! (r Any (case (extern cirka_dense_writable x) (k Int#) Any (1 x) (_ (extern cirka_dense_copy x)))) (let! (u Int# (extern cirka_dense_set_f r 0 1.0)) (extern cirka_dense_get_f x 0)))` を書き、MIR へ lowering し、Perceus を通し、インタプリタで動かす。
- 予想: `1.0` を返す (誤り)。`x` の後の使用 (`get_f x`) のための `dup` は、`case` の腕で `x` を合流へ渡す消費の直前、つまり借用の `writable` の後に置かれるので、検査は参照数 1 を見る。試験はこの誤りを再現したことを確かめ、Perceus の後の MIR を注釈に残す。
- 同じ式を `(extern cirka_dense_unique x)` で書いたものは `0.0` を返す (`dup` が呼び出しの前に来る) ことを確かめる。この 2 つを -O0 と -O2 (Core の最適化の後) で確かめる。
- 再現しなかった場合 (Perceus が `dup` を検査の前に置いた場合) は、その MIR と理由をこの節と FEAT-0328 のメモに書く。設計 (消費する外部関数) は変えない。借用する形の安全は `dup` の置き方の偶然に依存するからである。
- **U3 の結果** (`dense_borrowing_check_places_the_dup_after_the_check`・`dense_borrowing_check_loses_the_original_and_unique_keeps_it`): 試験は `get_f` の結果 `v` を `double_to_int(v * 10) + 2` にして終了コードで返す (誤りは 12、正しければ 2)。-O0 の Perceus の後の MIR で、`x` の `dup` は `cirka_dense_writable(x)` の呼び出しの **後** (`case` の腕で `x` を合流へ渡す直前) に置かれる。これを MIR のテキストの行の順で確かめる (予想した MIR は試験の注釈)。ただし U2 のランタイムとインタプリタの `cirka_dense_set_f` は書く前に自分でも書けることを確かめる (§8.3) ので、書く時点では `x` の参照数は 2 で、借用する形は静かに 1.0 を返さず `dense: aliased output` (終了コード 1) で止まる。試験は、12 か、`dense: aliased output` で止まることのどちらかを再現とみなす。どちらも `thaw x` の後に `x` を使う正しいプログラムが正しく動かないことを示し、設計は変えない。消費する形は -O0・-O2 とも 2 を返し (写し 1 回、漏れ 0)、`dup` は呼び出しの前に来る。
- **CI の結果** (run 52106258286、試験の `[dense-9.4]` の行): -O0・-O2 とも借用する形は `dense: aliased output` で止まった (12 ではない)。

### 9.5 経路ごとの試験と CI

- **スカラーに固定した実行**: 新しい試験 `dense_scalar_matches_interp` (`tests/cirkalang.rs`): `dense_kernels_bits.cirka` (FMA のカーネルの結果を f32 のビットの 16 進で出す) を、インタプリタと、`CIRKA_DENSE_KERNELS=scalar` を付けたネイティブ (debug・release) で動かし、標準出力がバイト単位で一致することを求める。同じプログラムを既定の経路で動かし、§7.3 の判定がすべて `ok` であることも求める (このプログラムは `.stdout` を持たず、`cirkalang_run` の対象から外すヘッダを付ける)。CI の `cirkalang-run` の群で毎回動く。
- **SIMD の経路**: GitHub の走者は AVX2・FMA・F16C を持つ。走者が持たなければ、ランタイムの単体試験は SIMD の比較を「飛ばした」と表示して通る (黙って通らない)。
  - 比べる試験は、比較を終えたときに `[dense-simd] SIMD comparison ran: avx2 (<群>)`、飛ばしたときに `[dense-simd] SIMD comparison skipped: ...` を標準エラーに直に書く (libtest は通った試験でも隠さない)。群は `element-wise`・`rmsnorm-rope`・`conversions`・`exp`・`dot`・`quantized-minus-128`・`gemv`・`gemm` の 8 つ。
  - CI (`.github/workflows/ci.yml` の Counts の段) は、ランタイムの単体試験を動かす `runtime` の群で、8 つの群のどれかの `ran` の行がなければ失敗し、`SIMD comparison skipped` の行があっても失敗する。比べる試験が消えたり絞り込まれたりしても気づける。
- **arm64**: `ci-cross: macos-runtime` が `aarch64-apple-darwin` のランタイムをビルドするので、NEON の経路のコンパイルが確かめられる。実行の確認は遠隔の Mac で任意 (`CIRKA_REMOTE_MAC_*`、結果は FEAT-0329 のメモ)。
- **Windows**: `ci-cross: windows-tests` がランタイムと試験のバイナリをビルドする。
- 使わないプログラムの記号の試験 (§8.8)。

## 10. 性能の計測 (FEAT-0330)

### 10.1 置き場所

`bench/dense/` は、`bench/http-server/` と同じく自前の実行のスクリプトを持つ。`bench/run.sh`・`scripts/bench-compare.sh` は `main.cirka` のないディレクトリを飛ばすので、既存の計測は変わらない。

```text
bench/dense/
├── run.sh               # 全部をビルドし、計測し、report.md と results.json を docs/artifacts/bench/dense/ に出す
├── report.py            # 表と比を作り、基準 (§10.3) を下回る行を先頭に出す
├── common/              # Rust・C の時間計測と入力の生成 (同じ乱数・同じ入力)
├── sgemm/      main.cirka  rust/main.rs  c/main.c  naive/main.c  args  check
├── q4gemv/     main.cirka  rust/main.rs  c/main.c  rust-intrin/main.rs  args  check
├── dot/        main.cirka  rust/main.rs  c/main.c  rust-intrin/main.rs  args  check
├── axpy/       main.cirka  rust/main.rs  c/main.c  args  check
├── softmax/    main.cirka  rust/main.rs  c/main.c  args  check
└── rmsnorm/    main.cirka  rust/main.rs  c/main.c  args  check
```

### 10.2 比べる相手

- **同じ算法**: Rust と C の版は、CirkaLang の版が呼ぶカーネルと同じ算法を、組み込み関数を使わずに素直に書く。`sgemm` は §7.4 と同じ区画 (MC・KC・NC・MR×NR)・詰め直し・マイクロカーネル (MR×NR の配列のアキュムレータを k のループで更新する素直なループ)。`q4gemv` は活性の Q8_0 への量子化と、行ごとの GGML の汎用の内積。ほかは素直なループ。
- **翻訳の旗**: Rust は `rustc -C opt-level=3 -C target-cpu=x86-64-v3 -C codegen-units=1 -C panic=abort`。C は イメージの clang (`$CIRKA_CLANG`) で `-O3 -march=x86-64-v3` (FP の縮約は clang の既定 `-ffp-contract=on`。式の中の `a*b+c` は FMA になる)。どちらも自動ベクトル化が効く。
- **組み込み関数の版** (`rust-intrin/`、記録だけ): `dot` と Q4_0 の内積は、`std::arch::x86_64` の AVX2・FMA で手で書いた Rust の版とも比べる (GGML の AVX2 の版と同じ形)。区画に分けた `sgemm` は素直な版に勝ちやすいので、この比で「組み込み関数で書いたものとの差」を見る。
- **素朴な版** (`naive/`、記録だけ): `sgemm` の 3 重のループ (i-k-j の順) の C。区画の効果の目安。
- **入力**: 値は正確に表せる小さな 2 進の数 (−2〜2 を 4 で割ったものなど) にし、`sgemm`・`dot` の結果がどの足し合わせの順序でも同じになるようにする。だから、検算の値 (`check`) は Rust・C・CirkaLang・インタプリタで一致する (`tests/bench.rs` の方式)。`softmax`・`rmsnorm` は検算を 3 桁に丸めて出す。
- **スレッド**: すべての版はスレッド 1 つ。`run.sh` は `taskset -c` で 1 つのプロセッサに固定する (あれば)。報告にスレッド数 1 と CPU の型 (`/proc/cpuinfo` の model name) と `kernelPath` を書く。

### 10.3 計り方と基準

- 各プログラムは、引数の大きさごとに、1 回が 0.2 秒以上になる回数だけカーネルを呼び、それを 5 回計り、中央値の 1 回あたりの ns と GFLOP/s (`sgemm` は 2mnk、`dot` は 2n、`q4gemv` は 2·行·列) を出す。時間は CirkaLang は `Std.Time.monotonic`、Rust は `Instant`、C は `clock_gettime(CLOCK_MONOTONIC)`。
- **検算は時計が止まってから計算する** (全版): 1 回の計測は、時計を読む → カーネルを `calls` 回呼ぶ (出力の配列を作る所を含む) → 時計を読む → その後で、残した出力の検算を計算する。検算は出力の全要素を読む (`sgemm` 1024 と `axpy` 1,048,576 では約 100 万要素で、CirkaLang は要素ごとに関数を呼ぶ) ので、時計の内に置くと CirkaLang だけが数 % 損をし、0.9 の基準を左右しかねない。各回の結果は使われたままにする (呼び出しを消せない)。`dot` は各回の結果を足し込み (時計の内)、その平均を検算にする (時計の外)。Rust は `measure` が出力 (`O`) と検算の関数を受け取り、C は `body` が出力を返して `sum` が検算を計算して解放し、CirkaLang は本体が検算を関数 (`Int -> Int`) として返し、`timed` が 2 回目の時計の値を渡して呼ぶ (検算がその読みより前に動きにくくする。ただし関数は引数を使わないので、展開されれば依存は消える。順番は IR で確かめる)。検算の回 (`check`) の出力は変わらない。
- 大きさ: `sgemm` は 64・256・512・1024 の正方。`q4gemv` は 4096×4096 と 11008×4096。`dot`・`axpy` は **16・64・256**・4096・1,048,576 (短い長さで呼び出しの固定費を見る)。`softmax`・`rmsnorm` は 256・4096・32000。
- 比は `CirkaLang の速さ ÷ 相手の速さ` (= 相手の時間 ÷ CirkaLang の時間)。
- **基準** (FEAT-0330 の受け入れ条件): `sgemm` の 256・512・1024 と `q4gemv` の 2 つの大きさで、Rust と C の両方に対して 0.9 以上。`report.py` は基準を下回る行を、報告の先頭 (表の前の「基準を下回る行」の節) に目立つように並べる。**基準を下回ってもジョブは失敗しない** (報告だけ。共有の走者は揺れるので、受け入れはチケットに記録した計測で判断する)。**検算の不一致 (結果の誤り)・ビルドの失敗・道具の誤りはジョブを失敗にする** (`ci-bench` と同じ)。ほかの行と組み込み関数の版の比は記録だけ (0.9 に届かなければ原因を調べてチケットにする。16-performance.md §1 の方針)。
- **CI**: 新しい制御行 `ci-dense-bench: 1` を、ジョブ `bench` に足した (`ci-bootstrap-measure` と同じ規則: bless なし (`ci-mode: bless` と並べると拒む)・`ci-cross` と並べない・6 つのジョブの 1 つを使うのでテストの並列を 1 つ減らす・行がなければ動かない)。1 つのジョブが順に動かす: `ci-bench` の比較の後、`ci-bootstrap-measure` の計測の前 (どれも、前のものが失敗しても動く)。単独でもジョブを動かし、リリースのコンパイラを自分で作る。イメージの中で `scripts/ci-docker.sh run bench/dense/run.sh` を動かし、`docs/artifacts/bench/dense/` (`report.md`・`results.json`・`ir/`・ログ `run.log`) を成果物 `dense-bench` にし、`report.md` を実行の要約に足す。失敗するのは `run.sh` が失敗したとき (上の検算の不一致・ビルドの失敗・道具の誤り) だけ。時間切れは、単独 80 分・`ci-bench` と一緒 100 分・`ci-bootstrap-measure` も一緒 170 分 (見積もり: コンパイラとランタイムのリリースのビルド 約 20 分、6 つのプログラムの各版のビルド 約 15 分、計測は 22 の大きさ × 77 回の実行で多くて 5 分、`q4gemv` 11008×4096 の入力 (4500 万の値) 込みで全体で約 45 分)。`.github/workflows/ci.yml` の先頭の説明と `scripts/ci-plan.py`・`tests/cross_build.rs` (`ci_dense_bench_runs_the_bench_job`) の制御行の試験も足した。
- **正しさの試験**: `tests/bench.rs` の `bench_programs` を `bench/dense/*/check` にも広げ、小さい引数で CirkaLang (インタプリタとネイティブ、漏れ 0) と Rust・C の検算が一致することを確かめる。`tests/ir_hashes.rs` の群に `bench/dense/*/main.cirka` を足す。
- 結果は 16-performance.md §4 の表と、この文書の §10.4 (計測の後に作る) に書く。既存の `ci-bench` の非回帰も確かめる (受け入れ条件)。
- U7a で決めた細部:
  - **入力**: 値 i (流れ s) は `((3i + s) mod 5 − 2) / 4` (−0.5〜0.5 の 4 分の 1 刻み)。Rust と C は `common/` に 1 つずつ置き、`main.cirka` は同じ式を各自に持つ (プログラムのモジュールはそのディレクトリからしか読めない)。積の和は 1,048,576 要素でも f32 で正確なので、`sgemm`・`dot`・`q4gemv` の結果はどの順序・FMA の有無でも同じになる。`q4gemv` の重みは同じ流れを Q4_0 にし (各ブロックの尺度は ±1/16)、活性は `q / 256` (流れの −2 の所は q = −127、ほかは 32 倍) にして、Q8_0 の尺度がちょうど 1/256 になるようにした。
  - **同じ演算**: `softmax` の Rust・C は、カーネルの `exp` (§7.6) を写して使い、f64 の Σ も §7.2 の順にするので、結果はカーネルとビット単位で同じになる。C は `-ffp-contract=on` で 1 つの式の中の `a*b+c` を FMA にするので、カーネルが積と和を別に丸める所 (`axpy`・`exp`・検算) は、積を別の文に分けた。
  - **検算 (checksum)**: 出力 y の `Σ ((i mod 1009) + 1) · rnd(yᵢ · scale)` (整数。rnd は 0 から遠い方への丸めを、どの言語でも同じ式で書く)。scale は `sgemm` 16・`axpy` 8・`q4gemv` 4096 (どれも整数になる)、`softmax`・`rmsnorm` 1000 (3 桁に丸める)。`dot` は `rnd(結果 · 16)` で、計る回では各回の結果の平均 (正確) を使う。`axpy` は α = 0.5 と −0.5 を交互に呼ぶので、計る回の後の y は入力に戻る。計る回でも検算を出し、`run.sh` (`report.py`) は同じ大きさのすべての版で一致することを確かめる。一致しなければ失敗にする (結果の誤り)。
  - **検算の回と計る回**: 引数が `check` なら小さい大きさの検算だけを出し (時間は出さない。`check` の 1 行目は `check`)、ほかの引数 (`args` は `measure`) なら計る。`sgemm` の検算の大きさは入力の周期 (5) の倍数を避ける (n が 5 の倍数だと積の全要素が 0 になり、何も計算しなくても検算が通る。`dot`・`axpy` などの 20・35・100 は 5 の倍数でも 0 にならない)。`sgemm` は 23 と 263 (263 は KC・MC をまたぎ、MR・NR の端数も出る)。
  - **行の形**: 計る回は大きさごとに `bench=<名前> size=<大きさ> calls=<回数> t_med=<ns> t_min=<ns> t_max=<ns> t_half=<ns か none> flops=<1 回の演算数> sum=<検算> kernel=<経路>` を 1 行出す (名前と経路と、`none` のときの `t_half` のほかは整数。時間は `calls` 回の 1 回の計測)。`kernel` は CirkaLang では `kernelPath`、Rust・C では `plain`・`intrin`・`naive`。`flops` は `softmax`・`rmsnorm` では 0 (GFLOP/s を出さない)、`axpy` は 2n。
  - **時間が回数に比例すること (`t_half`)**: 回数を倍にしていく校正は、最後に `calls / 2` 回の時間を計っている。その時間を `t_half=<ns>` として `t_max` の後・`flops` の前に出す (倍にしなかったとき、つまり最初の回数で 0.2 秒を超えたときは `none`)。`report.py` は `t_med / t_half` が 1.6〜2.4 の外の行を、報告の先頭近くの節に並べる (約 2 なら、呼び出しが全部時計の内にある)。`none` の行は比を出さず「比例は未確認」とする。**報告するだけで、ジョブは失敗にしない**。注意: (1) `t_half` は 1 回だけの計測で、冷えたキャッシュを含みうるので、範囲の外でも誤りとは限らない。(2) 比は呼び出しが回数に応じて時計の内にあることしか示さない。最後の 1 回だけが外に出ても、回数の少ない行 (1〜8 回。`sgemm` 1024 など) では比はほとんど変わらないので、`run.sh` は CirkaLang の各プログラムについて、`cirka build -O2` が LLVM に渡す IR (CirkaLang の最適化の後、LLVM の最適化の前) を `report.md` の横の `ir/<名前>.ll` に、それに `opt -O2` をかけた IR を `ir/<名前>.opt.ll` に書き、成果物 `dense-bench` で読めるようにする。前者で CirkaLang の最適化が時計とカーネルの呼び出しの順番を変えていないことを、後者で LLVM が変えていないこと (カーネルや時計の宣言に `memory(...)` の属性があるときに要る) を見る。
  - **確保**: CirkaLang の版は、計測 1 回ごとに出力の配列を作る (`axpy` は入力の y を写す)。Rust・C も計測 1 回ごとに同じことをする。`sgemm` の作業領域は、ランタイムと同じく呼び出しごとに 0 で埋めて確保する。
  - **条件**: どの版もスレッド 1 つ、Rust と C は同じ命令セット (x86-64-v3: AVX2 と FMA)。ただし **FMA の使い方は版で違う**: rustc は `a * b + c` を FMA にまとめないので、素の Rust の版は積と和を別に丸める。C は 1 つの式の中でまとめる (`-ffp-contract=on`)。CirkaLang の AVX2 のカーネルは FMA を使う。Rust に対する勝ちの一部は FMA の差かもしれない (`report.md` の条件に 1 行で書く。プログラムは変えない。FMA を使う Rust との比は、組み込み関数の版 (`dot`・`q4gemv`) で見る)。`report.md` の先頭に、スレッド数・CPU の型・`kernelPath`・翻訳の旗を書き、各行に回数・中央値・最小・最大を書く。

## 11. aCHC と Linalg

- **aCHC**: Phase 4 では使わない。カーネルとランタイムの関数は共通基盤なので、後で aCHC の `Cirka.Dense` (後期 H5 以降。`achc-desugar` の `prims.core` に同じ外部関数を宣言する) から使える。
- **Linalg** (`lib/cirkalang/linalg/`、f64 の `Matrix` と OpenBLAS): 変えない。f64 の精度の線形代数 (解く・分解する) は LAPACK が要る。後の作業: f32 の行列 (`Linalg.F32`、`Dense F32` の上) と、OpenBLAS がないときの `gemm` の代わりに §7.4 の `sgemm` を使うこと (§13)。

## 12. 実装の計画

1 つの単位は 1 つのエージェントで約 100 回の手番 (CI の修正を含む) に収める。各単位は自分のブランチと worktree で作り、CI のレーンを分ける。

| 単位 | チケット | 内容 | 主なファイル | 試験 | 依存 |
|---|---|---|---|---|---|
| U1 | FEAT-0328 | `cirka-kernels`: 種類の表・f16/bf16・量子化と復元・スカラーの参照のカーネル (§7 の順序)・自前の `exp` | `crates/cirka-kernels/` (新規)、`Cargo.toml` (ワークスペースの依存) | §9.1 | なし |
| U2 | FEAT-0328 | ランタイムの `DENSE`: オブジェクト・確保・解放・`ptr_fields`・写し・入口の検査・全 `cirka_dense_*` (スカラーの経路だけ。`cirka_dense_unique` は引数を消費する)・`cirka_rt.h`・05-runtime.md §1 の表 | `crates/cirka-runtime/src/dense/{mod,object,abi}.rs`、`object.rs`・`debug.rs`・`cycles.rs`、`crates/cirka-runtime/include/cirka_rt.h`、`Cargo.toml` | §9.2 のオブジェクト・検査・`cirka_dense_unique` | U1 |
| U3 | FEAT-0328 | コンパイラとインタプリタ: 最初に §9.4 の再現の試験、次に消費する外部関数の表 (`CONSUMING_EXTERNS`)・prim 表・lowering・`support.core`・`ww.rs` の表・`raising_extern`・MIR インタプリタの `DENSE` (所有の引数を含む)、`Std.Dense` の作成・読み書き・変換・バイト列・FFI の部分、記号の試験 | `tt.rs`、`cirkalang-lower/src/{lib.rs,support.core}`、`cirka-core/src/ww.rs`、`cirka-mir/src/{lower.rs,ir.rs,interp.rs,tests.rs}`、`lib/cirkalang/std/Std/Dense.cirka`、`tests/cirkalang.rs` | §9.4、`dense_basic`・`dense_quant`・`dense_ffi`・`dense_alias`・`fail/dense`・`dense_not_linked_when_unused`、interp の単体試験 | U2 |
| U4 | FEAT-0328 | `Std.Dense` のカーネルの API: 切り出し・行列・`Made`/`Out`/`DenseError`・`lend`・`Data.Borrow` の関数・全カーネルの関数 | `lib/cirkalang/std/Std/Dense.cirka`、`tests/cirkalang/run/v010/` | `dense_kernels`・`dense_errors`・`dense_slice`・`dense_scalar_matches_interp` | U3 |
| U5 | FEAT-0329 | x86_64 の SIMD: CPU の検出・`CIRKA_DENSE_KERNELS`・AVX2/FMA/F16C の全カーネル・`sgemm` の区画とマイクロカーネル・`.env.sample` | `crates/cirka-runtime/src/dense/{cpu,x86}.rs`、`.env.sample` | §9.2 の SIMD とスカラーの比較 (−128 を含むブロックを含む) | U2 |
| U6 | FEAT-0329 | arm64 の NEON の全カーネル、`ci-cross: macos-runtime` での確認、(任意) 遠隔の Mac での実行 | `crates/cirka-runtime/src/dense/neon.rs` | §9.2 と同じ比較 (−128 を含む)。クロスビルド、遠隔の実行 (任意) | U5 |
| U7 | FEAT-0330 | 計測: `bench/dense/`・Rust/C/組み込み関数の版・`run.sh`・`report.py`・制御行 `ci-dense-bench`・`tests/bench.rs` と `ir_hashes` の拡張・結果の記録 | `bench/dense/`、`.github/workflows/ci.yml`、`scripts/ci-plan.py`、`tests/{bench,ir_hashes,cross_build}.rs` | §10.3 | U4、U5 |

- 順序: U1 → U2 → (U3 → U4) と U5 を並べる → U6 → U7。
- **並べられるもの**: U3・U4 (フロントエンド・ライブラリ・インタプリタ) と U5 (ランタイムの SIMD) は触るファイルが重ならないので、別のレーンで並べてよい。U5 は振り分けの入口 (`dense/mod.rs`) を持ち、U3 は触らない。U6 は U5 の振り分けの形に従うので U5 の後。U7 の計測の部分は U4・U5 の後だが、Rust・C の版と `run.sh` の骨組みは U5 と並べて書き始めてよい。
- 各単位は、この文書の該当する節を実装に合わせて直す (設計を変えるなら先に文書と ADR)。

## 13. 後の作業

チケットは必要になったときに起票する。

- 要素の読み書きのインライン化 (Core の型 `Dense` と基本演算、一意性の解析への参加)。Phase 5 の計測で呼び出しの費用が効いたら。
- 外部の記憶域の配列 (`cirka_dense_wrap`、GGUF の写像。Windows・macOS の写像は OS 層)。Phase 6。
- 複数のスレッドの `gemm`・`gemv` (スレッドプール、05-runtime.md §9)。
- AVX-512・arm64 の `sdot`/`i8mm`/`fp16` の経路 (OS ごとの検出)。
- そのほかの量子化 (Q4_K・Q6_K など GGUF で多いもの)。Phase 6 のモデルの選び方で決める。
- 次元を型に持つ行列 (`Mat m k`、`Sized` と同じ考え) で、形の誤りをコンパイル時の診断にする。
- スカラーの `Float32` 型 (§3)。
- Linalg の f32 版と、OpenBLAS のないときの `sgemm` の利用。aCHC の `Cirka.Dense`。
- llama.cpp の出力との比較 (Phase 6)。
