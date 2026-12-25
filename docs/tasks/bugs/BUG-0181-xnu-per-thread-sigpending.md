# BUG-0181: XNU の sigpending はスレッドごとで、別のスレッドの待ちがシグナルを取れない

- 状態: done
- 重大度: major
- 発見箇所: P2C-2 の 2a-2 回目のレビュー (B・E・G)
- 関連: FEAT-0053, ADR-269, ADR-273

## 現象

主でないスレッドの `signal_wait` が EAGAIN になり、signalfd の模倣がシグナルを取らなかった。開始時の送り直しが
シグナルを 2 度届けうる。

## 原因

XNU は保留のシグナルをスレッドごとに持ち、`sigpending` は呼んだスレッドのものしか見せない。

## 修正

- [x] 回帰テストを追加 (`os::tests::a_signal_sent_to_the_process_reaches_a_waiting_thread`・`a_signal_pending_at_the_start_is_read_once`)
- [x] 修正: kqueue が報告した `s` を `{s}` の `sigwait` で取る (XNU の `__sigwait` はすべてのスレッドの保留を取る。xnu の
  bsd/kern/kern_sig.c で確かめた)。XNU が捨てたものは取らない。開始時の保留は `EVFILT_USER` で報告する。

## メモ

- 残る限界は 05-runtime.md §12 に書いた (別のスレッドの `sigwait`、送るときだけ無視していたもの、開始前に別のスレッドに保留のもの)。
