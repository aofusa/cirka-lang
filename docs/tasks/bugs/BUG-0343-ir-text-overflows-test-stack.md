# BUG-0343: `ir_text` が大きなプログラムでテストのスレッドのスタックをあふれさせる

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0340 (大きくなった理由を `ir_text` で調べた実行 52696079906)
- 関連: BUG-0340, FEAT-0336

## 現象

`ir_text` (`tests/ir_hashes.rs`、FEAT-0336 の a2aaae36 で追加) で `tests/cirkalang/run/v010/net_http_transport.cirka` の IR の文を出そうとすると、試験が SIGABRT で止まる。実行 52696079906 (木 7434869f) の misc のログ:

```
running 1 test
test ir_text ... 
thread 'ir_text' (64) has overflowed its stack
fatal runtime error: stack overflow, aborting
error: test failed, to rerun pass `-p cirka-integration --test ir_hashes`
```

7434869f と同じコンパイラの IR の門 (`ir_hashes`、実行 52610591212) は、このプログラムを同じ `compile_all` でコンパイルして通っている。

## 再現手順

CI の misc の組で、次の制御の行を付けて流す。

```
ci-shards: misc
ci-filter: --release -- --ignored --test-threads=1 ir_text
ci-cases: v010/net_http_transport.cirka
```

## 期待される動作

IR の門が通すプログラムなら、`ir_text` はどれでも IR の文を出す。

## 原因

`ir_text` は、libtest が試験ごとに作るスレッド (名前は `ir_text`) の上で `compile_all` を呼ぶ。このスレッドのスタックは std の既定 (2 MiB、`RUST_MIN_STACK` で変わる。CI では設定していない) である。コンパイラは深く入れ子になった項を再帰でたどるので、大きなプログラムでは足りない。

IR の門の `ir_hashes` は `cirka_testkit::run_cases` を使う。`run_cases` は `COMPILER_STACK` (512 MiB、予約だけで使った分だけ確保される) のスタックのスレッドを作り、`cirka_diagnostics::stack::set_budget` も設定してコンパイルするので、あふれない。

## 修正

- [x] 回帰テストを追加 (`cirka_testkit` の `on_compiler_stack_runs_a_recursion_deeper_than_the_default_stack` と `on_compiler_stack_resumes_a_panic_on_the_caller`)
- [x] 修正 (`cirka_testkit::on_compiler_stack`、`ir_text` がこれを使う: cb2d37d5・0c32edd8)

方針: `run_cases` と同じスレッドの作り方 (`COMPILER_STACK` のスタックと `set_budget`) を `cirka_testkit` の 1 つの関数にまとめ、`run_cases` と `ir_text` の両方がそれを使う。回帰テストは、その関数の中なら、既定のスタックではあふれる深さの再帰が通ることを確かめる単体テストにする。

## メモ

- 2026-12-30 BUG-0340 の診断は、`ir_text` の中で各プログラムの `compile_all` を `COMPILER_STACK` のスレッドで呼び、`set_budget` を設定する commit を置いた枝で取り直した。枝は 2 本で、同じ形の commit を 7434869f の上 (diag/p5-b0340-irt-a59d 3dcbe3aa) と 2485b0ad の上 (diag/p5-b0340-irt-rework f6937678) に置いた。どちらも main には入れない。
- 2026-12-30 取り直しの実行 52702353234 (3dcbe3aa) と 52702738859 (f6937678) は、どちらも success (`[ir-text] 2 passed, 0 failed, 0 skipped`)。復号した各版の文の長さと FNV-1a 64 は、それぞれの木の IR の門の `IRHASH` の行 (実行 52610591212 と 52687414127) と一致した。数えた版は net_http_transport の release と debug。
- 2026-12-30 修正の実装 (枝 fix/p5-b0343、CI での build と試験はこれから): cb2d37d5 は `cirka_testkit` に `on_compiler_stack(f)` を足した。`COMPILER_STACK` のスタックの新しいスレッドで `set_budget` を設定してから `f` を呼び、値を返す。`f` が panic したら `resume_unwind` で呼び出し側に再び投げる。`COMPILER_STACK` と `set_budget` を知る場所は内部関数 `spawn_compiler_thread` の 1 つで、`run_cases` の作業スレッドもこれで作る (scoped thread、case ごとの `catch_unwind`、監視、結果の順は変えていない)。単体テストは 2 つ: 64 KiB の局所配列を持つ非末尾再帰を 512 段 (32 MiB、既定の 2 MiB では溢れる) 通すものと、panic が呼び出し側に届くもの (`should_panic`)。0c32edd8 は `ir_text` の `compile_all` を `on_compiler_stack` 経由にした (診断の 3dcbe3aa と同じ形で、IR の文は変わらない)。
- 2026-12-30 `tests/bench.rs` と `tests/cirkalang.rs` (`on_stack`) のスレッドは動いているので触っていない。後でこの関数に寄せられる。
- 2026-12-30 CI (f48924e4)。b343-a (52717530342、`unit`・`misc`) は緑: `unit` は 61 個のテストの実行ファイルのうち `cirka_testkit` だけが 15 → 17 passed (足した 2 つ。`on_compiler_stack_runs_a_recursion_deeper_than_the_default_stack ... ok`)、全体で 1352 → 1354 passed、ほかの 60 個は統合の全体の実行 integ3-full (52691766529) と同じ。`misc` の組ごとの件数と libtest (241 passed・9 ignored) も同じ。b343-irt (52719004398、`ci-filter: --release -- --ignored --test-threads=1 ir_text`、`ci-cases: v010/net_http_transport.cirka`) も緑で `[ir-text] 2 passed, 0 failed, 0 skipped`: 復号した release と debug の文の長さと FNV-1a 64 (5998745・16fa34dcf0573d8f と 2662866・fae41399759fe39d) は、main の木の IR の門 (52691869424) の `IRHASH` の行と一致した。数え方は、取ってきたログの組ごとの行と libtest の `test result:` の行を Python で数え、integ3-full と比べたもの。main に入れるには、`run_cases` を全部のハーネスが使うので、統合の木で全体の実行と IR の門を通す。
- 2026-12-30 完了 (main 91a4c170 に統合済み。マージは 021124ec、コミットは `git log 021124ec^1..021124ec^2`)。統合の木の全体の実行 52746090960 は全ジョブが緑で、unit は前の全体の実行 52691766529 の 1352 から 1354 (`cirka_testkit` 15 → 17、この修正の 2 つの試験) に増え、ほかの組の件数は同じ。IR の門 52747200379 は 2263 行すべてが基準 52691869424 と同じ (`run_cases` を全部のハーネスが使うが、IR は変わらない)。b343-a (52717530342) と b343-irt (52719004398、`[ir-text] 2 passed`、IR の文の長さとハッシュが IR の門と一致) は上のとおり。
