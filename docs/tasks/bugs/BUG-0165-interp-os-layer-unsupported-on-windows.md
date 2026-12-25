# BUG-0165: Windows のインタプリタは OS 層 (ディレクトリ・子プロセス) を使えない

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0054 (P2C-3 の移植)
- 関連: FEAT-0054, FEAT-1035, ADR-253

## 現象

`cirka run --interp` (VM・参照インタプリタ) で、Windows では `crates/cirka-mir/src/os.rs` の関数が使えない。
`cirka_fs_list`・`cirka_fs_stat`・`cirka_fs_mkdir`・`cirka_fs_rmdir`・`cirka_fs_rename`・`cirka_os_getcwd`・`cirka_os_chdir`・
`cirka_os_hostname`・`cirka_os_spawn`・`cirka_os_wait`・`cirka_os_kill`・`cirka_os_communicate` は、
「`<名前>` is not supported by the interpreter on this platform yet」で終わる (`os_stub.rs`)。
標準出力・算術・データ型・文字列・記述子によるファイルの読み書きは動く。

## 再現手順

Windows 向けにクロスビルドした `cirka.exe` で、`Std.Fs` のディレクトリの一覧か `Std.Process` を使うプログラムを `run --interp` で動かす。

## 期待される動作

`std` で書けるもの (ディレクトリ・作業ディレクトリ・ホスト名・メタデータ・子プロセス) は Windows でも動く。
`std::os::unix` に頼る部分 (権限ビット・シグナル・`O_NONBLOCK` の `fcntl`・`poll`) は Windows の代わりの実装を持つ。

## 原因

`os.rs` が `std::os::fd`・`std::os::unix`・`poll`・`fcntl` と `/proc` を使う。FEAT-0054 の範囲 (スモークテストに足りる標準出力・算術・文字列) を
優先して、移植は報告にとどめた (ADR-253)。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

優先度は低い (遠隔ホストの実機検証 P2C-4 は、これを使わないプログラムで行う)。
