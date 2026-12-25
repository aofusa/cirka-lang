# BUG-0166: arm64 と Windows のインタプリタは C の関数を呼べない

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0053 (P2C-3 の移植)
- 関連: FEAT-0053, FEAT-0054, FEAT-1035, ADR-253

## 現象

`crates/cirka-mir/src/ffi.rs` の呼び出しの経路は、x86-64 System V の呼び出し規約 (整数 6 個・浮動小数 8 個のレジスタ、可変長引数の関数型で全部を渡す)
に頼る。arm64 (Apple の macOS、Linux の aarch64) と Windows (Win64) では動かないので、`call_at` は
「foreign calls are not supported by the interpreter on this platform (use a native build)」を返す。
`cirka_cstring_new` のように `malloc` を `ffi::call` で呼ぶプリミティブも、arm64 のインタプリタでは失敗する。
x86-64 の macOS は同じ規約なので動く (`dlsym` の `RTLD_DEFAULT` は macOS の値にしてある)。

## 再現手順

arm64 の macOS 向けの `cirka` で、`extern "C"` の関数 (`labs` など) を呼ぶプログラムを `run --interp` で動かす。

## 期待される動作

arm64 でも C の関数を呼べる (arm64 の規約: 整数 8 個・浮動小数 8 個のレジスタ、Apple では可変長引数はスタック)。
または、`malloc` など実行時が必要とする関数を、C の呼び出しの経路を使わずに実装する。
それまでは、報告のとおり、ネイティブのビルドを使う。

## 原因

呼び出しの経路が、1 つの可変長引数の関数型に全部の引数を詰める x86-64 専用の手法である (ffi.rs の先頭の説明)。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

`cirka_cstring_new`・`cirka_cstring_peek` など、C の呼び出しなしで書けるものから直せる。
