# BUG-0214: app のテストが暴走すると、CI のランナーがメモリを使い切って止まり、ログも残らない

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0325 (ダンジョン探索) の CI (run 51824528302、`test (apps)`) (2026-12-25)
- 関連: FEAT-0326, FEAT-1033, FEAT-1037

## 現象

`apps/games-core/dungeon` (f9542bd6) の CI で、app のテスト (`cargo test --test apps`) が始まって 26 秒後に、コンテナを動かすプロセスが `Killed` で止まり、続いてランナーが止まった:

```
(the step's script) line 15:  2537 Killed  scripts/ci-docker.sh run scripts/ci.sh "${args[@]}" 2>&1
##[error]The runner has received a shutdown signal. This can happen when the runner service is stopped, or a manually started runner is canceled.
```

ジョブはその 45 分後に失敗として終わり、成果物 (ログ) は 1 つもアップロードされなかった。どのケースが原因かは分からない。

## 再現手順

1 つのケース (または `cirka` の実行) で終わらない処理が走れば起きる。たとえば次のどれか:

- 終わらないループでの割り当て (プログラムでも、コンパイラでも)
- 終わらないループでの出力 (ハーネスの `run_process` は、標準出力・標準エラーを上限なしにメモリへ読む)

終わらない再帰は当たらない。ランタイムは `main` を 512 MiB (`CIRKA_STACK_SIZE`) のスタックのスレッドで動かすので、スタックはそこで `stack overflow` になる (コンテナの `--ulimit stack=-1:-1` は関係しない)。

## 期待される動作

暴走したケースだけが失敗し、その理由が報告され、ほかのケースとランナーは影響を受けない。

## 原因

2 つの上限がなかった。

1. コンテナのメモリに上限がない。メモリが尽きると、カーネル (または systemd-oomd) は、ランナーのプロセスを含むホストのプロセスを止める。
2. `tests/apps.rs` の `run_process` と `run_tool` (testkit の `run_with_stdin_timeout`) は、子の出力を上限なしに読む。

## 修正

- [x] `scripts/ci-docker.sh run` に、メモリの上限 `CIRKA_DOCKER_MEMORY` を加える (`auto` はホストのメモリから 2 GiB を引いた量。`--memory-swap` も同じ値)。CI の workflow は `auto` を設定する。`.env.sample` に追記した。
- [x] `tests/apps.rs`: 標準出力・標準エラーを 16 MiB (`OUTPUT_CAP`) までしか読まない。超えたらプロセスを止め、「16 MiB を超えて書いたので止めた」として失敗にする。`run_tool` も同じ `run_process` を使う。
- [x] 回帰テスト: `apps_harness_machinery` に、`yes` を動かすケースを追加 (上限で止まり、タイムアウト (300 秒) より十分前に失敗し、bless でも何も書かない)。
- [x] 設計書: 10-testing.md (CI のコンテナ)、18-apps.md §1.2 (ケースの実行)。
- [x] CI の全体の実行で、上限のもとでも全ジョブが通ることを確かめる。

## メモ

- レビュー (dd05daf6) のあと: 上限で止めたケースの失敗の文に、読めた出力の最初と最後の 2 KiB を入れる (`_build/test-failures` に残るので、何を繰り返していたかが分かる)。`/proc/meminfo` が読めないか 2 GiB 以下なら、上限なしと 1 行で言う。
- `--memory-swap` を `--memory` と同じにするので、コンテナはスワップを使わない。ビルドのジョブが上限 (約 14 GiB) に収まることは、全体の実行で確かめる (下の未完の項目)。
- 子が終わったあとの読み取りの `join` に期限がなく、パイプを持つ孫を待ってしまうのは、この修正の前からの問題なので BUG-0215 に分けた。

- ダンジョンの暴走の原因そのものは、この修正のあとの CI の実行で、止められたプロセスから分かる (FEAT-0325 で扱う)。
- メモリの上限の値は、GitHub のランナー (16 GB) で約 14 GiB になる。
- 2026-12-25: 全体の実行 bugs-1 (5feca0a9: BUG-0213・0214・0220 を統合した木) で、メモリの上限 (`auto`) のもとで全ジョブが通った (ビルドのジョブも上限に収まった)。追補 (96156c88・9f062d54) を含めた Phase 3 の候補の全体の実行でも確かめた。
