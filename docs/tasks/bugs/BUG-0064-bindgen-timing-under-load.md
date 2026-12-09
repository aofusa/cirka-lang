# BUG-0064: `bindgen_system_headers` の時間の検査がマシンの負荷で失敗する

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0147 の CI (`scripts/ci.sh`、2026-12-09)
- 関連: FEAT-0255

## 現象

`tests/bindgen.rs` の `bindgen_system_headers` は、`vulkan_core.h` の CirkaLang の出力全体を使うプログラムの検査と `-O2` の
コンパイルの時間を 30 秒以内と検査する (FEAT-0255 以前は 51 秒かかった)。測っていたのは経過時間なので、ほかのテストや
プロセスがマシンを使っていると延びる。

```
<vulkan/vulkan_core.h>: the CirkaLang output checked in 31.50s
```

負荷のないときは 2.5 秒前後で、これまでの CI の記録は 2.5〜21 秒とばらついている。上の失敗は、CI と並行してホストで
ビルドと別のコンテナを動かしていたとき。

## 再現手順

```sh
# CPU を使う別の仕事を並行させて
cargo test -q --test bindgen bindgen_system_headers
```

## 期待される動作

コンパイラの性能の後退 (51 秒) は検出し、マシンの負荷では失敗しない。

## 原因

時間の上限を経過時間 (`Instant::elapsed`) にかけていた。

## 修正

- [x] 回帰テストを追加 (`cirka-testkit` の `thread_cpu_time_reads_the_stat_line`)
- [x] 修正

上限をこのスレッドの CPU 時間 (`cirka_testkit::thread_cpu_time`、`/proc/thread-self/stat` の `utime + stime`) にかける。
コンパイラはテストのスレッドで動くので、ほかのプロセスに CPU を取られても CPU 時間はほとんど延びない。`-O2` の LLVM の
ツールは子プロセスなので数えない (コンパイラ自身の後退を検出するのが目的)。経過時間も表示する。
