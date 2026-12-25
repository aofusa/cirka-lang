# BUG-0182: libm_link が glibc の cbrt の丸めに頼っている

- 状態: done
- 重大度: minor
- 発見箇所: Mac での CirkaLang の実行テスト `v006/libm_link`、Mac での `cargo test -p cirka-runtime` (run 1)
- 関連: FEAT-0053, BUG-0028

## 現象

`cbrt 27.0` が macOS では `3` (期待は glibc の `3.0000000000000004`)。ランタイムの `exit_codes_and_signals`・`strerror_is_glibc_text`
も Linux の値を期待していた。

## 修正

- [x] ~~`libm_link` は libm を呼んだまま 12 桁に丸めて出す~~ (round 2a-4 で戻した。12 桁に丸めると glibc の `3.0000000000000004` と
  compiler-builtins の写しの `3` が同じに出て、BUG-0028 の回帰を Linux でも見逃す)。
- [x] `libm_link` は元の文に戻し、Linux の `.stdout` も変えない。CirkaLang の実行テストに OS ごとの期待の出力
  `<名前>.<os>.stdout` (`.exitcode`) を加え (`Case::expect_file`、10-testing.md §1)、`libm_link.macos.stdout` に Apple の `3` を書く。
- [x] `tests/achc/run/h4/extern_nullable.chs` は glibc の `fmemopen` の流れが全バッファなことに頼っていた (Darwin の `fmemopen` は
  FreeBSD のものでバッファを切る)。`fmemopen` の直後に `setvbuf(f, NULL, _IOFBF, 1024)` で全バッファにした。Linux の `.stdout` は同じで、
  `.warn` は上に足した 13 行の分だけ行番号が動いた。
- [x] `exit_codes_and_signals` は macOS では Darwin のシグナルを、`strerror_is_glibc_text` は Linux でだけ C ライブラリの文と比べる。
- [x] `text_chunks_end_with_whole_characters` は BUG-0171 (errno 0 が 1067) で落ちていた。
