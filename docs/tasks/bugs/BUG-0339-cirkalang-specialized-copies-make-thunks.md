# BUG-0339: CirkaLang の `foldl` の特化の写し (FEAT-0061) が、積み上げ値を 1 要素ごとにサンクにする (評価でリストの長さの深さの再帰になる)

- 状態: in-progress
- 重大度: major
- 発見箇所: BUG-0338 の a47 (実行 52542517792、`tests/cirkalang/run/v010/vulkan_image_png_stack.cirka` のネイティブの debug の実行)
- 関連: BUG-0338, FEAT-0061, FEAT-0112

## 現象

BUG-0338 の修正 (6ec23649) の後も、`vulkan_image_png_stack` (`CIRKA_STACK_SIZE=4M`) のネイティブの debug の実行が、1 行目を出す前に止まる (a47。時間切れではない)。同じ修正で `vulkan_readback_large` は通った。

その試験の LLVM IR (a47 の失敗の資料の `out.ll`) では:

- `Prelude.foldl$f2` は、FEAT-0061 の写し (静的な関数の引数の特化) で、`Vulkan.Image.revOnto` の `\r, x => x :: r` のものである。1 要素ごとに、新しい積み上げ値をサンク (`Prelude.foldl$f2$thk1`) にして、末尾呼び出しで回る。そのサンクは、前の積み上げ値を `cirka_force` してから cons を作る。`Nil` で最後の積み上げ値を `cirka_force` すると、サンクの鎖を再帰でたどり、深さがリストの長さになる。リストの引数も、評価済みと分からない値として `cirka_force` で確かめている。
- `Vulkan.Image.storedBack$w` は、入れ子の `revOnto` の呼び出しをサンク (`$thk38`〜`$thk41`) にして `foldl$f2` に渡す。
- 同じ形の `Prelude.foldl$f3` は、サンクを作らずに cons を作る。
- `Main.main` の中にも、同じ形のサンクが 35 ある (`Main.main$init$lam2$thk3`〜`$thk37`。どれも `cirka_force` と構成子の割り当てだけをする)。

06-ir.md の決まりでは、CirkaLang の `let` はすべて `let!` (正格) になり、`Lazy` だけがサンクになる。正格の言語のコードに、`Lazy` でないサンクができている。

BUG-0338 の修正は、PNG の各段を `foldl` (`revOnto`・`reverse`・`crc32`・`length`) で書いた。そのため、末尾呼び出しなら一定のスタックで回るという前提が、この写しでは成り立たない。

## 再現手順

```sh
# CI の cirkalang-run (a47) で、BUG-0338 の枝の vulkan_image_png_stack
# ネイティブの debug の実行の LLVM IR で、@"_C16Prelude.foldl$f2" が
# @"_C21Prelude.foldl$f2$thk1$thk" のサンクを割り当てる
```

## 期待される動作

CirkaLang のプログラムでは、`Lazy` のほかにサンクを作らない。特化の写しも、元の関数と同じく、引数を評価済みの値として扱う。`foldl` は特化しても一定のスタックで回る。

## 原因

<判明したら記入>

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ
