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

- [x] round 2a-4 (ADR-276、レビューの小 1・2・4): `signalfd` は kqueue を作ってから開始時の保留を見る (間の送信を失わない)。
  報告されたシグナルは動作を一度 `SIG_IGN` にしてすぐ戻して取る (XNU はすべてのスレッドの保留を消す。待たない)。knote は消さず、
  送信の報告の読みが同じシグナルの開始時の報告を消す。既定で無視するシグナルは見ている間だけ何もしないハンドラを入れる
  (`sys::fd_closing` で記述子を閉じるときに戻す)。テスト: `os::tests::{a_signal_sent_twice_is_read_once_and_again_after_the_read,
  a_signal_pending_at_the_start_then_sent_is_read_twice, a_watched_signal_ignored_by_default_stays_pending}`。

## メモ

- 残る限界は 05-runtime.md §12 に書いた (開始前に別のスレッドに保留のもの、開始時の報告の後に届いたその前の送信の報告、見張りの前に
  送られた既定で無視するもの)。前の版の限界のうち、別のスレッドの `sigwait` と送るときだけ無視していたものは、待たずに取るのでなくなった。
