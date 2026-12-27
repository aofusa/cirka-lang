# BUG-0215: app のハーネスは、プログラムが終わったあとも、パイプを持つ孫のプロセスの終わりを待つ

- 状態: in-progress
- 重大度: minor
- 発見箇所: BUG-0214 のレビュー (`tests/apps.rs` の `run_process`) (2026-12-25)
- 関連: FEAT-0326, BUG-0214, FEAT-0319

## 現象

`run_process` は、子が終わったあと、標準出力・標準エラーを読むスレッドを時間の制限なしに `join` する。子が起動した孫 (シェルの app の後ろで動かすジョブなど) がパイプの書き込み側を持ったまま動いていると、読む側は EOF にならず、ケースはスイートの見張り (1800 秒) まで止まる。タイムアウトや出力の上限でプロセスを止めるときも、`kill` は子にしか届かず、孫は残る。

## 再現手順

ケースのプログラムが `sleep 1000 &` のような後ろのジョブを残して終わる (シェルの app で `cirka-sh -c 'sleep 1000 &'`)。

## 期待される動作

子が終わったら、読む側は一定の時間 (たとえば 5 秒) だけ残りを待ち、そのあとは読めた分で結果を返す (または「パイプを持つプロセスが残っている」として失敗にする)。止めるときは、子のプロセスグループごと止める。

## 原因

`run_process` が `join` に期限を付けず、子を自分のプロセスグループに入れていない。testkit の `run_with_stdin_timeout` も同じ。

## 修正

- [x] 回帰テストを追加 (`apps_harness_machinery` に、後ろのジョブを残すスクリプト)
- [x] 修正 (子を新しいプロセスグループで起動し (`process_group(0)`)、止めるときはグループに `kill` する。子が終わったあとの `join` に期限を付ける)

## メモ

- 今のケースには当たるものがない (CI でシェルのケースはすべて短い時間で終わる)。
- 修正 (ADR-363): testkit の `run_with_stdin_timeout`・`run_group_with_timeout` と `tests/apps.rs` の `run_process` が、子を `process_group(0)` で起動し、タイムアウト・出力の上限・終了のあとにグループへ `kill` する。終わったあとの読み手は `PIPE_GRACE` (5 秒) だけ待ち、閉じなければグループを止めて `ErrorKind::ResourceBusy` で、読めた分つきで返す。ケースは「a process started by the case still holds its output」で失敗する。
- 読む側は共有バッファに書くので、読み手が終わらなくても読めた分を返せる。
- 回帰テスト: `apps_harness_machinery` の `holder`・`quiet` ケースと、testkit の 2 つの単体テスト。CI での結果待ち。
- `run_with_stdin` (時間の制限のないもの) は変えていない。
