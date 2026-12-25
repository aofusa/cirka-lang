# BUG-0160: macOS ではプログラムが見るシグナルの番号が Linux と違う

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0053 (P2C-2 の 2a 回目、プラットフォーム層の設計)
- 関連: FEAT-0053, ADR-259

## 現象

ランタイムはシグナルの番号を OS のまま渡す (`cirka_os_raise`・`cirka_os_signal_mask` のマスクの bit `s - 1`・`cirka_os_signal_wait`・
子の終了のシグナル)。errno は Linux の番号に写す (ADR-259) が、シグナルは写さない。1〜9・11・13〜15 は同じだが、macOS では
SIGBUS 10・SIGUSR1 30・SIGUSR2 31・SIGCHLD 20・SIGSYS 12 などが違い、32 以上のシグナルはない (`sigset_t` は 32 ビット)。
標準ライブラリやプログラムが Linux の番号 (SIGUSR1 = 10 など) を書いていると、macOS では別のシグナルになる。

## 再現手順

```sh
# macOS で、SIGUSR1 (10) を自分に送るプログラム
cirka run tests/cirkalang/run/v005/os_tool.cirka
```

## 期待される動作

プログラムが見るシグナルの番号が OS によらない (errno と同じく Linux の番号に写す)、または標準ライブラリが OS の番号を
定数として持つ。

## 原因

macOS の移植の第 2 段で、シグナルの番号の写像を決めていない。

## 修正

- [ ] 方針を決める (境界で Linux の番号に写すか、標準ライブラリの定数を OS ごとにするか)
- [ ] 回帰テストを追加
- [ ] 修正

## メモ
