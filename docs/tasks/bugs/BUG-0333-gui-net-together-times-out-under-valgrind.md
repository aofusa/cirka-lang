# BUG-0333: `gui_net_together` が valgrind のもとで、返事を待つ 30 秒の上限を過ぎて落ちる

- 状態: in-progress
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

推定。候補は 2 つある。

1. 描画が遅く、30 秒に間に合わない。このプログラムは `main` のスレッドで窓のループを回し (`requires: vulkan`、CI では lavapipe)、別のスレッドで TCP の往復をして、単調時計で 30 秒 (`limit()`) を過ぎるとあきらめる。lavapipe の描画は valgrind のもとで非常に遅い。
2. valgrind の既定のスケジューラは公平でない。描画のスレッドが実行の権利を取り続け、ネットワークのスレッドがほとんど進まない。

## 修正

- [ ] 回帰テストを追加 (上の再現手順の CI の実行が通ること)
- [ ] 修正: まず valgrind に `--fair-sched=yes` を付けて 1 回試す。通れば候補 2 が有力で、試験を外さずに済む。通らなければ、`async.cirka`・`os_tool.cirka` と同じく `-- memcheck: skip` と理由の行を付ける。行がずれると debug の IR が変わりうるので、IR の門 (`ir_hashes`) も流す。Phase 4 の後に、別の小さな単位で直す。

## メモ

- 2026-12-27: P4-5 の memcheck で見つかった。P4-5 では run の試験を変えない (守る範囲の差分を空のままにするため)。`net_` の対象として決めていた v010 の 17 本と `net_tcp`・`net_udp`・`net_recv_empty` は通った。`requires: vulkan` の試験は、もともと報告書で「valgrind は未実施」と書く扱いで、Phase 4 の条件には影響しない。
- 2026-12-28: 修正の案 1 (`--fair-sched=yes`) を、`gui_net_together` だけでなく、すべての memcheck の実行に付ける (`cirka_testkit::VALGRIND_OPTIONS`。`valgrind_command` と `tests/apps.rs` の memcheck が使う)。理由:
  - この設定が変えるのは、valgrind がスレッドを動かす順番だけで、memcheck が確かめる中身は変わらない。
  - スレッドを使い、時間の上限を持つ試験はほかにもある (ネットワークのサーバと相手のスレッド、音声のスレッドなど)。どれも同じ理由で落ちうるので、memcheck の実行の条件をそろえておく。
  - 試験ごとに付けるには、見出しの行を増やして解析と試験を足すことになる。valgrind の下で窓のループを回す試験が増えるたびに、付け忘れも起きうる。
  - 1 つのスレッドだけのプログラムでは順番を争わないので、時間は変わらない見込み。確かめるために、見つけた実行と同じ範囲 (`ci-cases: net_`、cirkalang-run) をもう一度動かし、件数と時間を run 52193857077 と比べる。
  - `--fair-sched=try` ではなく `yes` にする。対象の x86-64 Linux の valgrind では使えるので、使えない valgrind では、黙って元の錠に戻らずに起動の誤りで止まるほうがよい。ふつうの全体の実行でも、`misc` の `tests/harness_selftest.rs` の valgrind の試験が、この設定で valgrind を動かす。
  - callgrind の命令数 (`tests/bench.rs`、性能の門) は memcheck ではないので変えない。
