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

a50 (実行 52554034293、BUG-0338 の修正と stderr の末尾を出す試験の枠 b14682bc、`vulkan_image_png_stack` だけ) で、
ネイティブの debug の実行が `stack overflow` (終了コード 2) で止まることを確かめた。IR が示すとおり、サンクの鎖を
`cirka_force` が再帰でたどり、スタック (4 MiB) を使い切る。

サンクを作るのは Core → MIR (`crates/cirka-mir/src/lower.rs`) である。遅延の位置 (呼び出しの引数・遅延 `let`) の
構成子は、正格なフィールドの値が評価済みと分かるときだけその場で作り (`Lowerer::builds_now` / `safe_now`)、
そうでなければ `Lowerer::thunk` でサンクにする。`safe_now` と `builds_value` は大域変数のうちトップレベルの関数
(`Top::Fun`) だけを評価済みとし、関数でない大域変数 (`Top::Caf`) はまだ評価されていないかもしれない値とみなす。

- 最初の原因は **statics** (`crates/cirka-core/src/statics.rs` の `static_cons`、BUG-0048、Core の最後のパス) である。
  リテラルだけの構成子 (`I# 255`) を大域変数 `$staticN` に置き換える。置き換える前は、それを正格なフィールドに持つ
  構成子 (`255 :: rest`) は値だった (`safe_now` が `I# 255` を受け付ける)。置き換えた後は、フィールドが `Top::Caf` の
  大域変数になり、値でなくなる。`$staticN` は MIR で静的な構成子のオブジェクト (`Module::static_globals`) になり、
  評価済みなのに、そう扱われない。
- 同じ判定が `ww::is_value` / `safe` (`crates/cirka-core/src/ww.rs`) にもあり、`whnf_params` (MIR が `force` を
  省く仮引数、FEAT-0066) もそのような構成子や `$staticN` そのものを渡す呼び出しを「評価済みでない引数」と数える。
- `foldl$f2` (`revOnto` の `\r, x => x :: r` の写し) の呼び出しには、`storedBack$w` の `1 :: le16 n` などの
  `$staticN` を頭に持つ cons (`$thk38`〜`$thk41`。入れ子の `revOnto` の呼び出しではなく、この cons である) と、
  `png` の `120 :: 1 :: Nil`・`137 :: 80 :: …` から来る積み上げ値がある。そのため `whnf_params` の最大不動点で、
  `foldl$f2` の 2 つの仮引数はどちらも評価済みでなくなる。すると本体の `x :: z` (末尾のフィールドが正格で、`z` が
  評価済みと分からない) は作れず、1 要素ごとにサンク `foldl$f2$thk1` になる。`Nil` でそれを `cirka_force` すると、
  鎖の長さの深さの再帰になる。
- `foldl$f3` は `reverse` (`\acc, x => x :: acc`) の写しで、呼び出しは `Nil` と呼び出しの結果 (評価済み) だけを
  渡す。仮引数は評価済みになり、cons をその場で作る。
- `main$init$lam2` の 35 個のサンクも同じで、`$staticN` を頭に持つ cons と、そのサンクを末尾に持つ次の cons である。
- 関連して、**float-in** (`crates/cirka-core/src/strict.rs` の `float_expr`) は、アトムだけの構成子の `let!` を
  「値なので遅延と同じ」として遅延 `let` にする。アトムが失敗しうる CAF (関数でない大域変数) で、正格なフィールドに
  入るときは値ではない。構成子が使われなければ、CAF の評価 (と失敗) が起こらなくなり、正格な言語の評価の順序が
  変わる (`tests/cirkalang/run/v010/strict_copy_argument_error.cirka`)。

## 修正

- [ ] 回帰テストを追加 (6d5ea8e4: `static_constructor_globals_are_values`・`float_in_keeps_strict_constructors_of_unevaluated_globals`・run v010 の `strict_fold_copies_stack`・`strict_copy_argument_error`。`tests/ir_hashes.rs` の `IRTHUNKS`)
- [ ] 修正

## メモ
