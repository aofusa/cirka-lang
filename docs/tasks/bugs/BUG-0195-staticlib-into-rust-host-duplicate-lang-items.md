# BUG-0195: Cirka の静的なライブラリを Rust のプログラムにリンクすると、ランタイムの記号が std とぶつかる

- 状態: done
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

- [x] 回帰テストを追加 (`rust_to_cirka` を静的なアーカイブでもリンクする)
- [x] 修正

## メモ

- 案: アーカイブを作るときに、Cirka のオブジェクトとランタイムを 1 つの再配置可能なオブジェクトにまとめ (`ld -r`)、
  C の API と書き出した関数のほかの大域の記号を局所にする (`llvm-objcopy --keep-global-symbols`)。ランタイムの Rust の記号と
  compiler-builtins の数学関数 (BUG-0154) も外から見えなくなる。リンクの道具 (lld・llvm-objcopy) が要るかを確かめること。

- 2026-12-25 に修正した (ADR-289)。CI での確認は主セッションが行い、確認後に `done` にする。
  - `--emit=staticlib` のアーカイブは、モジュールとランタイムを 1 つの再配置可能なオブジェクトにまとめ、大域の定義を
    `cirka_rt_init`・`cirka_rt_shutdown` と書き出した関数だけにして、そのオブジェクト 1 つ (`lib<stem>.o`) を持つ。
  - 道具は新しい設定 `CIRKA_OBJCOPY` (`llvm-objcopy`、`.env.sample`) と、既存の `CIRKA_CLANG`・`CIRKA_NM`・`CIRKA_AR`。
  - 段 (`native::link_staticlib`): (1) ランタイムのアーカイブの写しで、弱い大域の定義のうち C の数学関数の名前 (`floor`・`fma` ...、BUG-0154) を
    `llvm-objcopy --localize-symbols` で局所にする。(2) `clang -nostdlib -r -Wl,--force-group-allocation -Wl,--undefined=<C API>` で
    モジュールの `.o` と写しを 1 つにする。(3) `llvm-objcopy --keep-global-symbols=<C API と書き出した関数> --remove-section=.llvm_addrsig` で、
    ほかの大域の定義を局所にする。(4) `llvm-ar qs` で新しいアーカイブにする。各段の誤りは段の番号と名前を言う。
  - `obj`・`cdylib`・実行ファイルは変えていない。
  - テスト: `tests/driver.rs` の `staticlib_keeps_only_the_api_and_the_exports_global` (release・debug のランタイムで、大域の定義が C の API と書き出した関数だけ、
    `floor` は未定義、`__dso_handle`・`__cxa_thread_atexit_impl` も未定義、メンバは 1 つの ELF、`SHT_GROUP` なし)、
    `exports_are_called_from_a_c_host`・`library_host_threads_run_exports` の大域の記号の確認、C のホストのリンクと実行 (`library_outputs_link_into_a_c_host` の
    staticlib は、ランタイムの内部の関数を直接呼ぶ確認を `obj` に限り、`library_host_threads_run_exports` が書き出した関数でスレッドのブロックと確保を確かめる)、
    `tests/ffi_examples.rs` の `rust_to_cirka` (静的なアーカイブと共有ライブラリの 2 つのプログラムが同じ出力。共有ライブラリを消してから静的なプログラムを動かす)、
    `native.rs` の `staticlib_is_one_object_with_the_api_global` (3 つの道具の引数)。
  - CI で最初に確かめること: (a) clang の `-r` のリンカ (GNU ld か lld) が `--force-group-allocation` と `--undefined` を受けること、
    (b) `llvm-objcopy` がアーカイブを書き換え、`--keep-global-symbols` が弱い定義も局所にすること、
    (c) `.init_array`・TLS・`.eh_frame` の入った 1 つのオブジェクトを C と Rust のホストがリンクして動かせること、
    (d) `rust_to_cirka` の `cargo build` (`-lm`・`-lpthread` の順序)。
  - 局所にする名前は C の数学関数の名前 (`native::C_MATH_FUNCTIONS`、接尾辞なし・`f`・`l`・`f128`) に絞った (主セッション)。
    `_` で始まらない弱い名前をすべて局所にすると、libm・libc にない名前 (compiler-builtins の `f16` の関数など) をランタイムの別のメンバが
    参照したとき、未定義のまま残ってホストのリンクが失敗しうる。libm が必ず定義する名前だけなら、その心配はない。
- 2026-12-25 独立レビュー (読み取りだけ): 阻むもの・重いものはなし (`clang -r` は GNU ld 2.42、`--force-group-allocation` は 2.31 から、
  `llvm-objcopy` はアーカイブをメンバごとに書き換え、未定義の記号は大域のまま。C のホストが使うのは `cirka_rt_*` と書き出した関数だけ)。
  指摘を受けて直した: 作業の名前に `<stem>` を付けた (`<stem>.keep.txt`・`<stem>.final/` など。同じ作業ディレクトリの 2 つの出力が
  ぶつからない)、ELF の拡張した節の数 (`e_shnum` が 0) を読む、`CIRKA_NM` と `kept_global_symbols` の説明。
  残す: `staticlib` のホストは `leak` の場合を動かさない (ランタイムの内部の記号が局所なので、わざと残す手段がない)。debug のランタイムの
  リークの報告そのものは `obj` の版が同じランタイムのコードで確かめ、`staticlib` の版はリーク 0 を確かめる。
- 2026-12-25 CI (1ccf21a4): 実行 51779336472 (lint・unit・misc) 成功。`staticlib_keeps_only_the_api_and_the_exports_global` (両方の
  ランタイム)・`library_host_threads_run_exports`・`native::tests::staticlib_is_one_object_with_the_api_global`・FFI の例 (6/0/0。
  `rust_to_cirka` は共有オブジェクトで動かしたあと、それを消して静的なアーカイブで動かす)。FFI の呼び出しの費用は、同じ型のランナーでの
  ほかの実行と同じ (C → Cirka は C → C の 4.6 倍、ポインタを渡す呼び出しで 6.4 倍)。feat/phase2bc に統合した (01605632)。
