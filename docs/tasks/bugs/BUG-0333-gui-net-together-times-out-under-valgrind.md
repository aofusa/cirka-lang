# BUG-0333: `gui_net_together` が valgrind のもとで、返事を待つ 30 秒の上限を過ぎて落ちる

- 状態: done
- 重大度: minor
- 発見箇所: P4-5 の memcheck の CI run 52193857077 (c3eb9d1f、`ci-cases: net_`、`ci-memcheck: 1`、shard cirkalang-run)、`tests/cirkalang/run/v010/gui_net_together.cirka`
- 関連: FEAT-0335, FEAT-1047, FEAT-0336

## 現象

`ci-memcheck: 1` で `gui_net_together` を valgrind のもとで動かすと、debug のネイティブの標準出力が `no reply within the limit` になり、期待の `reply: pong ping` と `the reply came at or after the sending round: True` と違って落ちる。

- `tests/lib.rs` は、valgrind の誤り (`valgrind_errors`) を出力の比較より先に確かめる。この実行は出力の違いで落ちたので、debug の実行では、終わるまで valgrind の誤りの報告はなかった。
- 返事が来なかったので、窓のループが返事を受け取る経路は、この試験では valgrind のもとで通っていない。TCP の往復そのものは、同じ実行の `net_tcp` や `net_http_*` などが valgrind のもとで通った。
- ケースは最初の失敗で止まるので、release の実行はしていない。
- ハーネスは、成功したケースの valgrind の回数だけを数える (`run_cases` の `Outcome::Pass`)。同じ実行の valgrind の 40 回は、成功した 20 件の分で、このケースの debug の 1 回は入っていない。
- valgrind なしのふつうの実行では通る (c3eb9d1f の全体の実行 run 52178708894 の `cirkalang-run`)。

## 再現手順

CI で `ci-shards: cirkalang-run`、`ci-memcheck: 1`、`ci-cases: gui_net_together` を指定する。

## 期待される動作

valgrind のもとでも、返事が上限の中に届いて通るか、valgrind で動かせない理由を付けて memcheck から外れる。

## 原因

`main` が上限の時刻 (`start + limit()`) を `G.withWindow` の前に読んでいたので、窓の上限が窓と GPU の用意の時間を含んでいた。valgrind の下ではこの用意に 30 秒より長くかかり、窓は最初の回であきらめていた。ネットワークのスレッドの試行の上限 (4000 回) も、同じく用意の前から数えていた。

- 時刻の診断: 捨てる枝 `diag/b0333-timeline` (d35f0862、マージしない) で、窓の回の時刻と、ネットワークのスレッドとサーバがどこまで進んだかを出させた。
  - valgrind なし (run 52222145817): 窓の回 0 は `start` から 95 ms、回 2 (137 ms) で「ping」を送った。ネットワークのスレッドは試行 28 回目に受け取り、返事は回 16 (143 ms) より前に届いた。
  - memcheck の下 (run 52222100356、`--fair-sched=yes` あり): 窓の回 0 は `start` から 35.0 秒で、その回で上限を過ぎて `no reply within the limit` になった。「ping」は送っていない。ネットワークのスレッドは、試行 443 回目 (1 回およそ 80 ms) に「stop」を受け取って止まった。
- 当初の候補 2 (valgrind の既定のスケジューラが公平でない) は、この失敗の原因ではなかった (メモの 2026-12-28)。
- 窓と GPU を valgrind の下で動かす memcheck のケースは、今のところこの試験だけである。P4-5 で memcheck に通した `gui_headless_audio`・`vulkan_image_*` は、窓も GPU も使わない。

## 修正

- [x] 修正: 上限を窓の最初の回から数える (`tests/cirkalang/run/v010/gui_net_together.cirka`)。
  - 窓は最初の回で「start」を送り、その回の時刻に 30 秒を足して締め切りにする。
  - ネットワークのスレッドは「start」を待ってから要求を待ち、「start」から 4000 回 (約 20 秒) の試行であきらめる。窓が「stop」を送る前に止まっても、ネットワークのスレッドは自分で終わる。
  - `withWindow` が失敗したときは、`main` が最後に送る「stop」で、ネットワークのスレッドが止まる (前と同じ)。
  - 上限の長さ (30 秒・4000 回) と期待の出力は変えない。
- [x] `--fair-sched=yes` を戻した (効いた証拠がないため。メモの 2026-12-28)。
- [x] 回帰テストを追加 (上の再現手順の CI の実行が通ること): `ci-cases: gui_net_together` と `ci-cases: net_` の memcheck で、debug と release の両方が valgrind の誤りなしに通る。
  - `gui_net_together` だけ (97、run 52227333570): debug と release が通り、valgrind 2 回、誤り 0。
  - `net_` (97b、run 52228039031): 21 ケースが通り、valgrind 42 回、誤り 0。ほかの 20 ケースは run 52193857077 と同じ。
- [x] IR の門で、変わるのが `gui_net_together` の 2 行 (release と `#debug`) だけである。
  - 97c (run 52229306732): main 1320fbf5 の 92 と比べ、変わったのはこの 2 行だけで、ほかの 942 行は同じ。

## メモ

- この memcheck で確かめられるのは、TCP と `Chan` の往復 (窓の回からネットワークのスレッドへ、サーバとの ping と pong、窓の回へ戻る返事) が valgrind の下で通ることである。窓と GPU の用意の時間は、上限に入れていない (それは valgrind の下では 35 秒かかる。原因の節)。
- 2026-12-27: P4-5 の memcheck で見つかった。P4-5 では run の試験を変えない (守る範囲の差分を空のままにするため)。`net_` の対象として決めていた v010 の 17 本と `net_tcp`・`net_udp`・`net_recv_empty` は通った。`requires: vulkan` の試験は、もともと報告書で「valgrind は未実施」と書く扱いで、Phase 4 の条件には影響しない。
- 2026-12-28: 修正の案 1 として、すべての memcheck の実行に `--fair-sched=yes` を付けた (bc4f49b9)。`ci-cases: net_` (93、run 52218923936) と `gui_net_together` だけ (93b、run 52219006368) の memcheck は、前と同じく debug の `no reply within the limit` で落ちた (ほかの 20 件は通り、valgrind の実行は 40 回)。時刻の診断 (原因) で、失敗は窓と GPU の用意の時間で説明でき、スケジューラの公平さは関係しなかったので、戻した。memcheck の実行の valgrind の設定は、Phase 4 と同じく `--leak-check=no` だけである。
- 2026-12-28: 直しの確認。97 (run 52227333570) と 97b (run 52228039031) の memcheck が通り、97c (run 52229306732) の IR の門で変わったのは `gui_net_together` の 2 行だけだった。閉じる。
