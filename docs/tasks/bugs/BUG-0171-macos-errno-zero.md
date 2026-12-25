# BUG-0171: macOS で成功の後の errno が 1067 になる (getContents)

- 状態: done
- 重大度: major
- 発見箇所: Mac での CirkaLang の実行テスト `v002/std_stdin`
- 関連: FEAT-0053, BUG-0170, ADR-273

## 現象

入力の終わりまで `IO.getLine` した後の `IO.getContents` が `Err Unknown error 1067 (os error 1067)` になった (`Ok ""` が正しい)。
da8d81d では `Link has been severed (os error 67)`。

## 期待される動作

入力の終わりの読みは errno を 0 にする。

## 原因

`os_errno(0)` が表の最初の隙間 (macOS の 67、EPROCLIM) を返した。だから `set_errno(0)` が 67 を書き、`errno()` は 1067 を返した。
`v005/net_tcp` (止まる) と `v007/net_recv_empty` (空のデータグラムが誤りになる) も、受け取りが errno 0 で終わりや空を示すところで
同じ原因で失敗したと考える (Mac の結果で確かめる)。

## 修正

- [x] 回帰テストを追加 (`tests::a_read_at_the_end_of_the_input_sets_errno_to_zero`、`darwin_errno` の `(0, 0)`)
- [x] 修正 (BUG-0170 の置換が 0 を 0 にする)
