# BUG-0331: Windows で `dense::tests::an_error_ends_a_program_that_does_not_unwind` が落ちる (子の標準エラーがテキストモードのままで、改行が CRLF になる)

- 状態: done
- 重大度: minor
- 発見箇所: P4-4g の Windows の確認 (CI の run 52168424786 の成果物 `cross-windows-tests`、16846189、`scripts/win-run-tests.ps1`)。`runtime-cirka_rt` の `dense::tests::an_error_ends_a_program_that_does_not_unwind`
- 関連: FEAT-0328, FEAT-0335, FEAT-0054

## 現象

`scripts/build-cross.sh windows --tests` が作る `runtime-cirka_rt.exe` を、Windows の実機で `scripts/win-run-tests.ps1` で動かすと、
110 本のうち 1 本が落ちる (109 passed、1 failed、4 ignored)。

```
---- dense::tests::an_error_ends_a_program_that_does_not_unwind stdout ----

thread 'dense::tests::an_error_ends_a_program_that_does_not_unwind' (23080) panicked at crates/cirka-runtime/src/dense/tests.rs:694:5:
cirka: dense: out of bounds
```

このテストは自分の実行ファイルを子として起こし (`out_of_bounds_without_unwinding`)、子の終了コードが 1 で、標準エラーに
`dense: out of bounds\n` があることを確かめる。終了コードの検査は通る。子の標準エラーのバイトは `cirka: dense: out of bounds\r\n` で、
`\n` の前に `\r` がある。

## 再現手順

```sh
# CI の成果物 cross-windows-tests を _remote/<dir> に置いてから (15-gpu-and-remote.md §3.3)
scripts/remote.sh win run pwsh -NoProfile -NonInteractive -File scripts/win-run-tests.ps1 -Dir _remote/<dir> -Filter runtime
```

## 期待される動作

本物のプログラムと同じく、子の標準エラーの文は `\n` で終わる (ランタイムの `io::fatal` は文の後に `\n` を書く)。

## 原因

Windows の層 (`crates/cirka-runtime/src/sys/windows.rs`) の `process_setup` が、標準の記述子 0〜2 を `_setmode(fd, O_BINARY)` で
バイナリにする。本物のプログラムでは `startup` が、単体テストでは `windows_*` のテストの `setup` が、これを呼ぶ。子の
`out_of_bounds_without_unwinding` は呼んでいないので、子の fd 2 は UCRT の既定のテキストモードのままになり、`io::fatal` の `\n` が
`_write` で `\r\n` に変わる。

ランタイムの不具合ではない。テストの子が、本物のプログラムの起動と同じ準備をしていないためである。自分の実行ファイルを子として
起こすほかのテスト (dense の 2 本と alloc の 1 本) は、libtest 自身の出力 (`1 passed`) だけを見るので、これに当たらない。

## 修正

- [x] 子 `out_of_bounds_without_unwinding` の初めで、Windows では `crate::sys::process_setup()` を呼ぶ (本物のプログラムの `startup` と同じ準備)
- [x] 回帰テスト: このテスト自身。Windows の実機で `runtime-cirka_rt` の全部が通ること。Linux の CI ではこの行はコンパイルされないので、`ci-cross: windows-tests` のジョブでコンパイルを確かめる
  - CI の実行 52178708894 (c3eb9d1f、batch 3c の全体の実行) の `cross (windows)` が、直したテストを含めてコンパイルし、成果物 `cross-windows-tests` を作った (99 ファイル、manifest 61 行)。
  - その成果物を Windows の実機で `scripts/win-run-tests.ps1` で動かした (2026-12-27)。`runtime-cirka_rt` は `110 passed; 0 failed; 4 ignored` (直す前は 109 passed、1 failed)。全体は `61 run: 61 passed, 0 failed, 0 skipped` (CirkaLang のプログラム 30 本の release と debug、`runtime-cirka_rt`)。ログは `docs/artifacts/remote/win/run-20261227T223306Z.log` (git 管理外)。

## メモ

- このテストは FEAT-0328 (37d5f4e2、2026-12-27) からあり、main 2eff3f98 にもある。Phase 4 では、これまで Windows の実機で
  `runtime-cirka_rt` を動かしていなかったので、初めて出た。BUG-0329 の変更 (AArch64 の macOS のコード生成) とは関係しない
  (Windows はもとから溢れの領域を使う)。
- 同じ確認で、CirkaLang のプログラム 60 本 (release と debug) は全部通った。
- main には c3eb9d1f (2026-12-27) で入った。
