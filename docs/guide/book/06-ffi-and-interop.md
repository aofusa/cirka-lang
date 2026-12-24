# C との連携 (FFI)

[目次 (README)](../README.md) | 前: [05-effects-caps-sessions.md](05-effects-caps-sessions.md) | 次: [07-testing-and-debugging.md](07-testing-and-debugging.md)

CirkaLang は C の ABI で C の関数を呼び、C からも CirkaLang の関数を呼べます (両方向)。FFI は、メモリ安全の境界です。
C 側の値は、型で決めた形で受け渡し、危険な操作は `Foreign` ライブラリの関数にまとめてあります。

## 1. C の関数を呼ぶ: `extern "C"`

`extern "C" { … }` のブロックに、C の関数の型を書きます。`import Foreign;` で、C の型 (`CInt`・`CChar`・`CSize`・`Ptr a` など) と
補助の関数が使えます。

- 引数と結果の型には、`Int`・`Float`・`Bool`、C の型、`Ptr a`、C の型を包んだデータ型 (`data Pid { MkPid CInt; }`) が使えます。
- 結果が `IO` の関数は副作用を持ちます (`IO CSize`)。`IO` のない関数は純粋とみなされます。
- 別名の記号は、`= "sym"` で指定します。
- 外のライブラリは、`extern "C" link "m" { … }` でリンクします (`m` は libm)。

```cirka
-- Calling C (spec-v0.0.2.md §8): scalars, the C types of `Foreign`,
-- wrappers of them, `Bool`, and C strings.
import Foreign;

extern "C" {
  fn labs(Int) -> Int;
  fn abs(CInt) -> CInt;
  fn toupper(CInt) -> CInt;
  fn sqrt(Float) -> Float;
  fn strlen(Ptr CChar) -> IO CSize;
  fn getpid() -> IO Pid;
}

-- A wrapper of a C type crosses as the C type.
data Pid { MkPid CInt; }

fn positive(x0 : Pid) -> Bool {
  match x0 {
    MkPid p => fromCInt p > 0;
  }
}

fn main() -> IO () do {
  printInt (labs (0 - 42));
  -- Passed as a 32-bit `int`: the low bits of 2^32 - 5 are -5.
  print (fromCInt (abs (MkCInt (4294967296 - 5))));
  print (primIntToChar (fromCInt (toupper (MkCInt 97))));
  printFloat (sqrt 2.0);
  p <- getpid;
  print (positive p);
  n <- withCString "hello, C" (\s => strlen s);
  print (fromCSize n);
  s <- withCString "round trip" (\s => peekCString s);
  putStrLn s;
  buf <- (mallocBytes 16 : IO (Ptr CInt));
  pokeInt32 buf 0 (0 - 7);
  pokeInt32 buf 1 9;
  a <- peekInt32 buf 0;
  b <- peekInt32 buf 1;
  print (a, b);
  freeBytes buf
}
```

```output
42
5
'A'
1.4142135623730951
True
8
round trip
(-7, 9)
```

数学のライブラリを使う例です。`fma` は、掛け算と足し算を 1 回の丸めで行います。

```cirka
-- The math functions of the C library, linked with `link "m"`.
extern "C" link "m" {
  fn cbrt(Float) -> Float;
  fn fma(Float, Float, Float) -> Float;
  fn floor(Float) -> Float;
}

fn main() -> IO () do {
  print (cbrt 27.0);
  -- Rounded once: `0.1 * 10.0 - 1.0` is 0 with two roundings.
  print (fma 0.1 10.0 (negate 1.0), floor (negate 2.5))
}
```

```output
3.0000000000000004
(0.00000000000000005551115123125783, -3)
```

glibc の `cbrt` は正しく丸められないので、27 の立方根は 3.0000000000000004 になります (ここで使う Docker の glibc の場合です。C のライブラリによって結果は変わりえます)。`fma` は 1 回しか丸めないので、`0.1 * 10.0 - 1.0` が 0 にならず、小さな値が残ります。

## 2. C から CirkaLang の関数を呼ぶ: コールバック

C が関数のポインタを受け取るとき、CirkaLang の関数を `"wrapper"` の関数で `FunPtr` に包んで渡します。
`FunPtr` は、使い終わったら `freeFunPtr` で解放します (解放しないとリークで、`cirka test` では失敗します)。
`"wrapper"` の関数はクロージャも包めます。解放を忘れないためには、`callback (mkIntFn f)` で線形な `Callback` にし、`callbackPtr` で C に渡すポインタを取り出します。`Callback` は `Release` で `freeFunPtr` されます。

次は、C の標準ライブラリの `qsort` に、CirkaLang の比較関数を渡す例です。

```cirka,native
import Foreign;

extern "C" {
  fn qsort(Ptr CInt, CSize, CSize, FunPtr (Ptr CInt -> Ptr CInt -> IO CInt)) -> IO ();
  fn mkCompare(
    Ptr CInt -> Ptr CInt -> IO CInt
  ) -> IO (FunPtr (Ptr CInt -> Ptr CInt -> IO CInt)) = "wrapper";
}

fn compareInts(p : Ptr CInt, q : Ptr CInt) -> IO CInt do {
  a <- peek p;
  b <- peek q;
  pure (if (a < b) { -1 } else if (a > b) { 1 } else { 0 })
}

fn main() -> IO () do {
  cmp <- mkCompare compareInts;
  xs <-
    withArray [MkCInt 5, 3, 9, -1, 4] (\p => do {
      qsort p 5 4 cmp;
      peekArray 5 p
    });
  freeFunPtr cmp;
  print xs
}
```

```output
[MkCInt (-1), MkCInt 3, MkCInt 4, MkCInt 5, MkCInt 9]
```

C から呼ばれるコールバックは機械語が要るので、この例は `cirka run --interp` では動かず、ネイティブで実行します
([07-testing-and-debugging.md](07-testing-and-debugging.md) の「インタプリタと REPL」)。

コールバックは、ランタイムの知っているスレッドから呼ばれなければなりません。コールバックの中のパニックはプロセスを終えます (spec-v0.0.6.md §1.5)。

## 3. 構造体・共用体・列挙・定数

`extern "C"` のブロックの中に、C の型の宣言も書けます。

| 項目 | 書き方 |
|------|--------|
| 構造体 | `struct Pt { x : CInt; y : CInt; }` (パックされた構造体は `packed struct`) |
| 共用体 | `union U { i : CInt; f : CFloat; }` |
| 列挙 | `enum Color : CInt { Red = 0; Green = 1; }` |
| 不透明な型 | `type FILE;` |
| 定数 | `const MAX : CInt = 100;` |

構造体は、レジスタで渡る小さなものも、メモリで渡る大きなものも、値で受け渡せます。フィールドの読み書きは、`Pt.x p`・`Pt.set_y 7 p` のように生成される関数で行います。

## 4. C のヘッダから宣言を作る: `cirka bindgen`

C のヘッダ (`.h`) から、`extern` の宣言を自動で作れます。`libclang` を使うので、`CIRKA_LIBCLANG` で場所を指定できます (`.env`)。

```sh
cirka bindgen header.h -o foo.cirka
cirka bindgen --allowlist='vk*' --link=vulkan vulkan_core.h -o vulkan.cirka -- -I include
```

| オプション | 内容 |
|------------|------|
| `--allowlist=PATTERNS` | 出力する宣言の名前 (参照する型も出力する) |
| `--file=PATTERNS` | 出力する宣言のあるファイルのパス |
| `--pure=PATTERNS` | `IO` なしで宣言する関数 |
| `--link=LIB` | リンクするライブラリ |
| `--module=NAME` | モジュール名 |
| `--syntax=legacy\|v2` | 出力の構文 (既定は v2) |
| `-- …` | 以降を clang の引数にする |

aCHC の `achc bindgen [options] HEADER.h [-o FILE.hs]` は、同じ入力から Haskell の `foreign import` の宣言を作ります (`--extern` で `extern "C"` のブロック)。

## 5. 安全性の注意

CirkaLang に `unsafe` の印はありませんが、C との境界は検査されません。検査されないのは、次の 2 つです。

- C の関数の中と、`extern` の宣言。宣言の型・純粋かどうか (`IO` を付けるか) が実際の C の関数と合っていることは、利用者が責任を持ちます。
- `Ptr a` の読み書きと確保・解放 (`peek`・`poke`・`peekInt32`・`mallocBytes`・`freeBytes`・`withArray` など) と `freeFunPtr`。`Foreign` にまとめてありますが、コンパイラも実行時も検査しません (C と同じ)。
  解放した後の読み書き・二重の解放・範囲の外の読み書き・`freeFunPtr` の後に C からコールバックを呼ぶことは、メモリ安全を壊します。
  こうした操作は小さな関数に閉じ込め、`Release` を持つ線形な型で包んでください。

この 2 つを使わないコードは、メモリ安全です。

## 次の章

[07-testing-and-debugging.md](07-testing-and-debugging.md): テストを書き、デバッグします。

---

[目次 (README)](../README.md) | 前: [05-effects-caps-sessions.md](05-effects-caps-sessions.md) | 次: [07-testing-and-debugging.md](07-testing-and-debugging.md)
