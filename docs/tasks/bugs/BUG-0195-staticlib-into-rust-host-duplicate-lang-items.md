# BUG-0195: Cirka の静的なライブラリを Rust のプログラムにリンクすると、ランタイムの記号が std とぶつかる

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-1041 の `examples/ffi/rust_to_cirka` (2026-12-25 の bless の実行 51728057442)
- 関連: FEAT-1040, FEAT-1041, BUG-0154

## 現象

`cirka build --emit=staticlib` のアーカイブを Rust のプログラムにリンクすると、リンクが失敗する。

```text
rust-lld: error: duplicate symbol: __rustc::rust_begin_unwind
>>> defined at lib.rs:214 (crates/cirka-runtime/src/lib.rs:214) ... in archive libdemo.a
>>> defined at panicking.rs:612 (library/std/src/panicking.rs:612) ... in archive libstd-….rlib
rust-lld: error: duplicate symbol: rust_eh_personality
```

## 再現手順

`examples/ffi/rust_to_cirka/build.rs` を、`libdemo.so` の代わりに `libdemo.a` を `cargo:rustc-link-lib=static=demo` でリンクするように
戻して、`build.sh` を動かす。

## 期待される動作

C のホストと同じく、Rust のホストも静的なアーカイブをリンクできる。

## 原因

アーカイブの中のランタイム (`cirka-runtime`、`no_std` の staticlib) は、`#[panic_handler]` (`rust_begin_unwind`) と
`rust_eh_personality` を大域の記号として定義する。Rust のプログラムは std の同じ記号を持つので、二重の定義になる。
`cdylib` はバージョンスクリプトで動的な記号を C の API に限るので、ぶつからない (サンプルは `cdylib` を使う)。

## 修正

- [ ] 回帰テストを追加 (`rust_to_cirka` を静的なアーカイブでもリンクする)
- [ ] 修正

## メモ

- 案: アーカイブを作るときに、Cirka のオブジェクトとランタイムを 1 つの再配置可能なオブジェクトにまとめ (`ld -r`)、
  C の API と書き出した関数のほかの大域の記号を局所にする (`llvm-objcopy --keep-global-symbols`)。ランタイムの Rust の記号と
  compiler-builtins の数学関数 (BUG-0154) も外から見えなくなる。リンクの道具 (lld・llvm-objcopy) が要るかを確かめること。
