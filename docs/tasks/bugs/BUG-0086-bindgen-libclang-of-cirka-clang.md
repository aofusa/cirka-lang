# BUG-0086: `CIRKA_LLVM_VERSION` の LLVM がないと、`CIRKA_CLANG` の LLVM の libclang があっても bindgen が libclang を読み込めない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0306 (項目 4・5 のホストの試験。`tests/bindgen.rs` の 4 つの試験)
- 関連: FEAT-0306, FEAT-0048, FEAT-1000

## 現象

`CIRKA_LIBCLANG` が空で、`CIRKA_LLVM_VERSION` (既定と `.env.sample` は 23) の LLVM が入っていない環境では、`CIRKA_CLANG` に
入っている LLVM の clang を指定しても、`achc bindgen`・`cirka bindgen` が libclang を読み込めずに終わる。LLVM 18 だけのホスト
(`CIRKA_CLANG=clang`、`CIRKA_LLVM_VERSION` は `.env.sample` の 23) で、`tests/bindgen.rs` の `bindgen_golden`・
`bindgen_system_headers`・`bindgen_cli_syntax`・`bindgen_run` がすべてこれで失敗した。

```text
error: cannot load libclang (tried libclang-23.so.23, libclang-23.so.1, libclang-23.so, /usr/lib/llvm-23/lib/libclang.so.1, libclang.so.1, libclang.so): libclang.so: cannot open shared object file: No such file or directory; set CIRKA_LIBCLANG to its path
cirka bindgen: no declarations written
```

## 再現手順

```sh
# LLVM 18 だけのホスト (/usr/lib/llvm-18/lib/libclang.so.1 がある)
CIRKA_CLANG=clang CIRKA_LLVM_VERSION=23 CIRKA_LIBCLANG= cirka bindgen tests/bindgen/gen/extern.h
```

## 期待される動作

`CIRKA_LIBCLANG` が空で `CIRKA_LLVM_VERSION` の libclang がないときは、bindgen が組み込みヘッダを使う `CIRKA_CLANG` の LLVM の
libclang を読み込む。

## 原因

`crates/cirka-bindgen/src/clang.rs` の `load` が探す名前は `CIRKA_LLVM_VERSION` の版のものと、版のない `libclang.so.1`・
`libclang.so` だけで、`CIRKA_CLANG` (組み込みヘッダの場所を `-print-resource-dir` で聞くのに使っている) の LLVM を見ない。
Ubuntu の LLVM の libclang は `/usr/lib/llvm-<版>/lib` にあり、そこは動的リンカの既定の検索先ではない。

## 修正

- [x] 回帰テストを追加 (cirka-bindgen の単体テスト `clang::tests::libclang_candidates`、`tests/bindgen.rs` の
      `bindgen_finds_the_libclang_of_cirka_clang`: `CIRKA_LLVM_VERSION=0` (入っていない版) で `cirka bindgen` が `extern.cirka` を出力する)
- [x] 修正

## メモ

- 探す順 (`candidates`): `CIRKA_LIBCLANG` (与えたらそれだけ) → `CIRKA_LLVM_VERSION` の名前 (`libclang-23.so.23` など、これまでと同じ)
  → `CIRKA_CLANG -print-resource-dir` (`<prefix>/lib/clang/<major>`) の `<prefix>/lib` の `libclang-<major>.so.<major>`・
  `libclang-<major>.so.1`・`libclang.so.1`・`libclang.so` → 版のない `libclang.so.1`・`libclang.so`。
- Docker (LLVM 23、`CIRKA_CLANG=clang-23`) では最初の候補で読み込むので何も変わらない。Docker の `/usr/lib/llvm-23/lib` には
  `libclang.so.1` がなく、`libclang.so`・`libclang-23.so.1`・`libclang-23.so.23` がある。ホスト (Ubuntu の LLVM 18) の
  `/usr/lib/llvm-18/lib` には `libclang.so.1` もある。
- 組み込みヘッダの場所はこれまでも `CIRKA_CLANG` に聞いていたので、libclang と組み込みヘッダの LLVM がそろう。
