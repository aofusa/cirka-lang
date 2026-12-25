# FEAT-1043: Windows の I/O 層 (ソケット・イベントループ・プロセス・シグナル)

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0054
- 設計: [05-runtime.md](../../design/05-runtime.md) §12.1

## 概要

FEAT-0054 の第 2 段の 1 で、ランタイムの Windows の OS 層 (メモリ・スレッド・ファイル・コンソール・時計) を移植した。I/O の残りは
`sys/windows.rs` の代わりの関数が `sys::unsupported` で「… is not supported on Windows yet」と終えている。これを Windows の
仕組みで実装する。

## 作業内容

- [ ] ソケット: Winsock (`WSAStartup`、`SOCKET` と UCRT の記述子の対応、非ブロッキング、`WSAGetLastError` の errno への写し)
- [ ] イベントループ: I/O 完了ポート、または `WSAPoll` (`poller.rs` の `poller/windows.rs`、起こしはポストする完了通知)
- [ ] プロセス: パイプ付きの `CreateProcessW` (コマンドラインの組み立ては MSVC の規則の逆)、待ちと終了コード、`communicate`
- [ ] シグナルの代わり: コンソールの制御イベント (`SetConsoleCtrlHandler` の Ctrl+C・Ctrl+Break) を signalfd の形で
- [ ] `fcntl` (`O_NONBLOCK` など) の要るところ
- [ ] コンソールの入力の UTF-16 化 (`ReadConsoleW`)。標準入力はバイナリのモードなので、今はコンソールの行が `\r\n` で終わる。
  `ReadConsoleW` で読むときに `\n` にする (第 2 段の 1b のレビュー)

## 受け入れ条件

- [ ] 遠隔の Windows で、ソケット・イベントループ・プロセスの run テストが通る
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ
