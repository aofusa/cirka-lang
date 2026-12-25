# BUG-0169: インタプリタの OS 層は macOS 向けに整えたが、動かして確かめていない部分が残る

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0053 (P2C-3 の 2 回目のレビュー)
- 関連: FEAT-0053, FEAT-1035, ADR-253, BUG-0165, BUG-0166

## 現象

`crates/cirka-mir/src/os.rs` (ディレクトリ・ホスト名・子プロセス・`kill`) は macOS でもコンパイルでき、次のとおり macOS の値に直した (Linux は変えていない)。

- `EAGAIN` は 35 (Linux は 11)。ほかの定数 (`ESRCH` 3・`EIO` 5・`ECHILD` 10・`ENOTDIR` 20・`EINVAL` 22) は同じ。
- ホスト名は `/proc/sys/kernel/hostname` の代わりに `gethostname` (`ffi::hostname`)。
- `cirka_strerror` は glibc の表 (`errno_text.rs`) の代わりに `strerror_r` (`ffi::strerror`)。
- `kill` の守りは、`/proc/self/task` を Linux でだけ見る (macOS のスレッドの番号はプロセスの番号ではない)。

次は直していない。macOS で動かして確かめてもいない (CI は Linux で、遠隔の macOS では P2C-4 がスモークテストだけを動かす)。

- 上の macOS の経路 (`EAGAIN` の値・`gethostname`・`strerror_r`・`kill` の守り) に、macOS で動くテストがない。
- `crates/cirka-mir/src/run_tests.rs` の `the_host_name_is_the_kernels` は期待値を `/proc/sys/kernel/hostname` から読むので、Linux 以外では `ignore` にしてある。macOS では `gethostname` と比べる形に直す。
- 標準ライブラリがエラー番号を数で比べる箇所 (`Std.Fs`・`Std.Os`・`Std.Process` の `cirka_errno` の使い方) は、Linux の番号を前提にしていないか調べていない。macOS では `ELOOP`・`ENOTEMPTY`・`ENAMETOOLONG` などの番号が Linux と違う。
- ネイティブのランタイム (`crates/cirka-runtime`) の `errno_text.rs` と OS 層は Linux だけ (P2C-2 の 2 回目の範囲)。
- Windows の `cirka_strerror` は、Win32 のエラー番号に Linux の表を当てる (BUG-0165 の範囲: OS 層ごと報告にしてある)。

## 再現手順

macOS 向けの `cirka` で `run --interp` し、存在しないパスを開く・`Std.Os` でホスト名を読む・`Std.Process` の `kill` を呼ぶプログラムを動かして、
エラー番号・文・ホスト名が `libc` のものと一致するか確かめる。

## 期待される動作

macOS でも、エラーの番号と文・ホスト名・子プロセスの動作が、ネイティブのプログラムと同じになる。

## 原因

OS 層は Linux で作り、Linux の値と `/proc` を前提にしていた。

## 修正

- [ ] macOS で動くテスト (`#[cfg(target_os = "macos")]`) を足す
- [ ] 標準ライブラリのエラー番号の使い方を調べ、OS ごとの違いを吸収する
- [ ] ランタイムの `errno_text.rs` を OS ごとにする (P2C-2)

## メモ

スモークテスト (`--version`・`check`・`run --interp` で標準出力のプログラム) の経路ではない。
