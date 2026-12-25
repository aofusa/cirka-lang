# BUG-0180: kqueue のイベントの写しが epoll と違う

- 状態: done
- 重大度: major
- 発見箇所: P2C-2 の 2a-2 回目のレビュー (A・F)、Mac での `evloop::tests::a_watch_runs_once_per_readiness`
- 関連: FEAT-0053, ADR-270, ADR-275

## 現象

パイプの書き手が閉じたとき、読む端が `RDHUP` になり `HUP` が出なかった (`hhelhloh.` の期待に合わない)。自分の
`shutdown(SHUT_WR)` が `HUP` になった (Linux は `EPOLLOUT` を出し続ける)。

## 期待される動作

同じ場面で Linux の epoll が出すもの (`pipe_poll`・`tcp_poll`)。

## 原因

kqueue はどの記述子の終わりも `EV_EOF` で出し、写しが記述子の種類を知らなかった。

## 修正

- [x] 回帰テストを追加 (`poller::tests`、`evloop::tests` のパイプ・ソケット・通常のファイル・`/dev/null`)
- [x] 修正: 登録のときに `fstat` で種類を調べて watch に持ち、それで写す。通常のファイルは `EPERM`。
- [x] 起こしの `NOTE_TRIGGER` に受け箱の `data` を載せた (C)。閉じた標準の流れは子に渡さない (D)。
- [x] round 2a-4 (Mac の 3 回目): kqueue は `/dev/null` を `EINVAL` で断った。Linux の epoll も `EPERM` で断るので (`poll` がない)、
  文字装置の `EINVAL` を `EPERM` にし、ブロック装置も `EPERM` にした (テスト `dev_null_is_refused_as_by_epoll`。両方の OS で `EPERM`)。
- [x] round 2a-4: `net::tests::datagrams_and_their_sender` は直前に送ったデータグラムを読めなかった。ランタイムは大きさを調べない
  (`MSG_TRUNC` なし) ので、XNU のループバックが入力のスレッドへ渡すため `sendto` の後に届くことが原因と見た。テストは読む前に `poll` で待つ。

## メモ

- kqueue はループの受け箱が持ち、最後の参照 (リモートを含む) で閉じる。Linux の eventfd と同じ寿命なので変えていない。
