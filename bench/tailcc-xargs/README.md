# bench/tailcc-xargs: AArch64 で `tailcc` の溢れた引数をスレッドの領域に置く費用

[BUG-0334](../../docs/tasks/bugs/BUG-0334-arm64-tailcc-overflow-area-cost-unmeasured.md) の測るプログラム
([22-games-2d.md](../../docs/design/22-games-2d.md) §11.1)。
BUG-0329 の修正 (f6a8ba19、ADR-389) の後、AArch64 では、レジスタに乗らない `tailcc` の引数がスタックではなく
スレッドの領域 `@cirka.xargs` (macOS では Mach-O の TLV) を通る。その費用を、修正の前 (6ee8e541) と後 (f6a8ba19) の
コンパイラで同じソースを作って比べる。

| プログラム | 中身 | 引数 | 溢れる引数 |
|---|---|---|---|
| `a/` | 互いに末尾で呼ぶ 2 つの関数 `xaPing`・`xaPong` が、合わせて n 歩進む。1 歩は値を混ぜる計算 2 回 | 回数と `Int` 9 個 (10 個) | 2 |
| `b/` | 自分を 2 回呼ぶ (末尾でない) 木の形の再帰 `xbTree` (fib の形)。呼び出しと戻りの両方を含む | 深さと `Int` 9 個 (10 個) | 2 |
| `c/` | 基準。A と同じ形 (関数・呼び出し・1 歩に 2 回) を `xcPing`・`xcPong` でする | 回数と `Int` 7 個 (8 個) | 0 |
| `d/` | A を `Float` でする (`xdPing`・`xdPong`)。1 回の計算で、各値を重みの和が 1 の 3 つの値の平均にする。浮動小数点の引数のレジスタも 8 個 | 回数と `Float` 10 個 (11 個) | 2 (`Float`) |

22 §11.1 の表との違い:

- A は、自分を末尾で呼ぶ 1 つの関数ではなく、互いに末尾で呼ぶ 2 つの関数にした。コード生成が自己の末尾呼び出しを
  ループに変える (FEAT-0066) ので、1 つの関数では呼び出しも `@cirka.xargs` も残らない。
- 2 つの関数は、放っておくと Core のインライン化で 1 つになる (CI の 1 回目で、A と C がそうなった)。Core は、ラッパーだけが
  呼ぶワーカー (`f$w$c`) を「1 回だけ呼ばれる関数」として、ラッパーの呼び出し元に写す。写しの数を n、大きさを size
  (節点) として `(n − 1) × size ≤ 500` (`COPY_BUDGET`) なら写す。互いに呼ぶ組の小さいほうが相手に入り、自己の
  末尾呼び出しになって、ループになる。そこで `main` が各関数を 3 回ずつ呼び (相手からの呼び出しと合わせて n = 4)、
  1 歩に計算を 2 回して size を大きくした。LLVM のインライン化の限度も超える。
- C は「8 個の `Int`」を、回数と値 7 個にした (A は回数と値 9 個)。形は A と同じなので、A − C の差は溢れた引数の分になる。
- D は、回数 (`Int`、整数のレジスタ) と `Float` 10 個。`%` (arm64 では `fmod` の呼び出しになる) は使わない。
  掛け算と足し算だけで、IR に `contract`・`fast` の印がなく、積和の融合もないので、結果は機械によらない。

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
  aarch64-apple-darwin 向けに -O2 で作り、LLVM の最適化の後の IR とアセンブリで確かめる (CI の misc の組):
  A・B・D の熱い関数が `@cirka.xargs` に書き込んで読み込むこと、C が使わないこと、A・C・D の 2 つの関数が
  どちらも残り、互いを `musttail` で呼び、自分を呼ばず、ループ (ブロックの閉路) がないこと、B が自分をちょうど
  2 回呼びループがないこと、熱い関数が相手 (B は自分) のほかに何も呼ばないこと (LLVM の組み込みは除く)、
  浮動小数点の演算に緩める印も積和の融合もないこと。

## 1 回あたりの差

比 (後 / 前) は、本体の重さで薄まる (A の 1 歩は約 100 の演算)。ゲームの中の呼び出しの費用を見積もるには、
1 回あたりの差 (ns) も記録する: `(後 − 前) / 回数`。

- A・C・D: 回数は n (歩の数。1 歩に 1 回、相手を呼ぶ)。
- B: 深さ d の木の呼び出しの数 `calls(d) = 1 + calls(d − 1) + calls(d − 2)`、`calls(0) = calls(1) = 1`、
  つまり `calls(d) = 2 F(d + 1) − 1` (F はフィボナッチ数、F(1) = F(2) = 1)。d = 34 で 18454929。
  どの呼び出しも (`main` からの最初の 1 回も) 溢れる 2 つの引数を領域に置くので、これで割る。

判断の規則 (A か B の遅れが 3 % と C の揺れの大きいほうを超えるか) は 22 §11.1 のとおり、比で決める。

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
  # 回数: A・C・D は n、B は 2 F(n + 1) − 1
  if [ $p = b ]; then
    calls=$(echo "f0 = 0; f1 = 1; for (i = 0; i < $n + 1; i++) { t = f1; f1 = f0 + f1; f0 = t }; 2 * f0 - 1" | bc)
  else
    calls=$n
  fi
  echo "$p: before $b ns, after $a ns, ratio $(echo "scale=4; $a / $b" | bc)," \
    "per call $(echo "scale=4; ($a - $b) / $calls" | bc) ns ($calls calls)"
done
```

C の揺れは、C の 11 回ずつの中の幅 (最大 / 最小) と、C の比の 1 からの離れで見る。判断は 22 §11.1 のとおり。

時間を測る前に、Mac で両方の版の逆アセンブルを確かめる (BUG-0334 の「測る前に確かめる」)。
比べるのは 2 つのコンパイラなので、**両方の版で形が同じ** (インライン化がなく、ループがない) でなければならない。
片方だけがインライン化していたら、比は意味をなさないので測らない。

```sh
for v in before after; do
  otool -tV $W/bin/a-$v > $W/a-$v.s; otool -tV $W/bin/b-$v > $W/b-$v.s
  otool -tV $W/bin/c-$v > $W/c-$v.s; otool -tV $W/bin/d-$v > $W/d-$v.s
done
grep -c 'xaPing\|xaPong' $W/a-before.s $W/a-after.s   # 両方に 2 つの関数があり、互いへの b がある
grep -n 'cirka.xargs' $W/a-after.s                     # 後: 熱い関数の中の TLV の読み書き
```

- A・C・D: 両方の版で、2 つの関数の入口のラベルがあり、それぞれの最後が相手への `b` (末尾の分岐) で、
  自分の中へ戻る分岐 (ループ) がない。後の版の A・D では、TLV (`_cirka.xargs@TLVPPAGE`) の読み書きがある。
  前の版では、スタックの引数を取る関数の最後が外の関数 (C の関数) への分岐でない。
- B: 両方の版で、`xbTree` が自分を 2 回 `bl` で呼ぶ。
- C: 両方の版で、熱い関数の命令が同じ。
