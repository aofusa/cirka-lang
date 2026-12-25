# BUG-0182: libm_link が glibc の cbrt の丸めに頼っている

- 状態: done
- 重大度: minor
- 発見箇所: Mac での CirkaLang の実行テスト `v006/libm_link`、Mac での `cargo test -p cirka-runtime` (run 1)
- 関連: FEAT-0053, BUG-0028

## 現象

`cbrt 27.0` が macOS では `3` (期待は glibc の `3.0000000000000004`)。ランタイムの `exit_codes_and_signals`・`strerror_is_glibc_text`
も Linux の値を期待していた。

## 修正

- [x] `libm_link` は libm を呼んだまま 12 桁に丸めて出す (期待の出力は bless で作る)。
- [x] `exit_codes_and_signals` は macOS では Darwin のシグナルを、`strerror_is_glibc_text` は Linux でだけ C ライブラリの文と比べる。
- [x] `text_chunks_end_with_whole_characters` は BUG-0171 (errno 0 が 1067) で落ちていた。
