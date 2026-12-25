# BUG-0170: macOS で set_errno した値が errno で戻らない

- 状態: done
- 重大度: major
- 発見箇所: Mac での `cargo test -p cirka-runtime` (`net::tests::a_stream_emptied_by_a_read_waits_without_system_calls`)
- 関連: FEAT-0053, ADR-259, ADR-273

## 現象

`set_errno(9999)` の後の `errno()` が 8999 になった。テストの表明が `extern "C"` のコールバックの中で落ち、テストのバイナリ全体が止まった。

## 期待される動作

`set_errno(v)` の後の `errno()` はどの値でも `v`。

## 原因

`os_errno` が `linux_errno` の逆になっていなかった (`e > 1000` を `e - 1000` にし、表にない値をそのまま返した)。

## 修正

- [x] 回帰テストを追加 (`sys::darwin_errno::tests`、`tls::tests::errno_reads_back_what_was_set`。Linux でも動く)
- [x] 修正: 写しをすべての値の置換にした (`sys/darwin_errno.rs`)。`ENOTSUP`・`ENOATTR` は一対一にするため `1000 + n`。
- [x] round 2a-4 (ADR-277): ファイルの API が返す `ENOTSUP` (45) を Linux の 95 にし、`EOPNOTSUPP` (102) を `1102` にした
  (前は `ENOTSUP` が「Unknown error 1045」と読めた)。置換と全数のテストはそのまま。
- [x] テストのコールバックは `crate::guard` の中で動かし、表明の失敗を記録してテストの終わりに落とす (バイナリを止めない)。
