# bench/tailcc-xargs: AArch64 で `tailcc` の溢れた引数をスレッドの領域に置く費用

[BUG-0334](../../docs/tasks/bugs/BUG-0334-arm64-tailcc-overflow-area-cost-unmeasured.md) の測るプログラム
([22-games-2d.md](../../docs/design/22-games-2d.md) §11.1)。
BUG-0329 の修正 (f6a8ba19、ADR-389) の後、AArch64 では、レジスタに乗らない `tailcc` の引数がスタックではなく
スレッドの領域 `@cirka.xargs` (macOS では Mach-O の TLV) を通る。その費用を、修正の前 (6ee8e541) と後 (f6a8ba19) の
コンパイラで同じソースを作って比べる。

| プログラム | 中身 | 引数 | 溢れる引数 |
|---|---|---|---|
| `a/` | 互いに末尾で呼ぶ 2 つの関数 `xaPing`・`xaPong` が、合わせて n 歩進む | 回数と `Int` 9 個 (10 個) | 2 |
| `b/` | 自分を 2 回呼ぶ (末尾でない) 木の形の再帰 `xbTree` (fib の形)。呼び出しと戻りの両方を含む | 深さと `Int` 9 個 (10 個) | 2 |
| `c/` | 基準。A と同じ形を `xcPing`・`xcPong` でする | 回数と `Int` 7 個 (8 個) | 0 |
| `d/` | A を `Float` でする (`xdPing`・`xdPong`)。浮動小数点の引数のレジスタも 8 個 | 回数と `Float` 10 個 (11 個) | 2 (`Float`) |

22 §11.1 の表との違い:

- A は、自分を末尾で呼ぶ 1 つの関数ではなく、互いに末尾で呼ぶ 2 つの関数にした。コード生成が自己の末尾呼び出しを
  ループに変える (FEAT-0066) ので、1 つの関数では呼び出しも `@cirka.xargs` も残らない。2 つの関数はどちらも、
  コンパイラ (Core の 60 節点) と LLVM のインライン化の限度より大きく、呼び出し元が 2 つある (`main` と相手)。
- C は「8 個の `Int`」を、回数と値 7 個にした (A は回数と値 9 個)。
- D は、回数 (`Int`、整数のレジスタ) と `Float` 10 個。値は 2^20 より小さい整数で、どの歩みも丸めがない。

## ファイル

- `<x>/main.cirka`: プログラム。引数は回数 (B は深さ) 1 つ。標準出力にすべての値から作る検査値を 1 行
  (`A n=… sum=…`)、標準エラーに時間 (`A ns=…`、`Std.Time.monotonic` で測った熱い部分のナノ秒) を出す。
  表示は `main` (実行時の引数のない関数) だけがする。9 個以上の引数を取る関数の最後の呼び出しは C の関数でない。
- `<x>/args`: 測るときの引数 (A・C・D は 2 億歩。B の深さは、修正の前のコンパイラで 0.5 秒ほどになるように
  Mac の最初の実行で決め直す)。
- `<x>/check`: 短い実行 (1 行目が引数、残りが標準出力)。`tests/bench.rs` の `tailcc_xargs_programs` が、
  Linux x86-64 の MIR インタプリタとネイティブで確かめる。期待値は、プログラムを写した Python のモデルで求めた
  (bless ではない)。
- `tests/targets.rs` の `tailcc_xargs_programs_use_the_overflow_area_on_aarch64` が、今のコンパイラで
  aarch64-apple-darwin 向けに -O2 で作り、LLVM の最適化の後の IR とアセンブリで、A・B・D の熱い関数が
  `@cirka.xargs` に書き込んで読み込むこと、C が使わないこと、A・C・D の 2 つの関数が互いを `musttail` で呼び
  (ループにならず、インライン化されず)、B が自分を 2 回呼ぶことを確かめる (CI の misc の組)。

## 比べ方

コンパイラとランタイムは、CI の成果物 `cross-macos` を使う。f6a8ba19 と 6ee8e541 のそれぞれで、制御行
`ci-cross: macos-runtime` と `ci-shards: none` の実行で作る。ライブラリは 2 つの版で同じなので
(2 つの差は `crates/cirka-codegen-llvm` だけ)、どちらも 6ee8e541 の `lib/cirkalang` を使う
(今の checkout の `lib/cirkalang` は、古いコンパイラでは読めないことがある)。

以下は Mac (arm64) の checkout の中で動かす。`BEFORE`・`AFTER` は 2 つの成果物を展開したディレクトリ、
`LIB` は 6ee8e541 の `lib/cirkalang` を置いたディレクトリ、`W` は作業ディレクトリ (どれも作業ディレクトリの中)。

```sh
# 作る (-O2、release のランタイム)
for v in before after; do
  if [ $v = before ]; then art=$BEFORE; else art=$AFTER; fi
  for p in a b c d; do
    CIRKA_RUNTIME_DIR=$art/rt/aarch64-apple-darwin CIRKA_CLANG=clang CIRKA_LIB_DIR=$LIB \
      $art/cirka build -O2 --build-dir=$W/build/$v-$p -o $W/bin/$p-$v bench/tailcc-xargs/$p/main.cirka
  done
done

# 同じ出力 (終了コード 0、標準出力が同じ)
for p in a b c d; do
  n=$(cat bench/tailcc-xargs/$p/args)
  $W/bin/$p-before $n > $W/$p-before.out 2> /dev/null && $W/bin/$p-after $n > $W/$p-after.out 2> /dev/null &&
    cmp $W/$p-before.out $W/$p-after.out && echo "$p: same output"
done

# 時間: 前と後を交互に 11 回ずつ。中央値の比 (後 / 前)
for p in a b c d; do
  n=$(cat bench/tailcc-xargs/$p/args)
  rm -f $W/$p-before.ns $W/$p-after.ns
  for i in 1 2 3 4 5 6 7 8 9 10 11; do
    for v in before after; do
      $W/bin/$p-$v $n 2>&1 > /dev/null | sed -n 's/.* ns=//p' >> $W/$p-$v.ns
    done
  done
  b=$(sort -n $W/$p-before.ns | sed -n 6p)
  a=$(sort -n $W/$p-after.ns | sed -n 6p)
  echo "$p: before $b ns, after $a ns, ratio $(echo "scale=4; $a / $b" | bc)"
done
```

C の揺れは、C の 11 回ずつの中の幅 (最大 / 最小) と、C の比の 1 からの離れで見る。判断は 22 §11.1 のとおり。

時間を測る前に、Mac でも次を確かめる (BUG-0334 の「測る前に確かめる」):

```sh
otool -tV $W/bin/a-after | grep -n 'xaPing\|xaPong\|cirka.xargs'   # 熱い関数の中の TLV の読み書きと、相手への b
otool -tV $W/bin/a-before | grep -n 'xaPing\|xaPong'                # 前: スタックの引数。最後が外の関数への分岐でない
otool -tV $W/bin/c-before > $W/c-before.s && otool -tV $W/bin/c-after > $W/c-after.s   # C の熱い関数は同じ命令
```
