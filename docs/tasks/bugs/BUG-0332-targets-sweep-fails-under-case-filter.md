# BUG-0332: 対象ごとのオブジェクトの試験が、ケースの絞り込み (`ci-cases`) のもとで、絞り込む前の件数と比べて落ちる

- 状態: done
- 重大度: minor
- 発見箇所: P4-5 の memcheck の CI run 52187189534 (`ci-cases: dense_`、shards cirkalang-run,misc)、`tests/targets.rs` の `run_tests_compile_to_objects_for_each_target`
- 関連: FEAT-0054, FEAT-1047, FEAT-0328

## 現象

`CIRKA_TEST_FILTER` (CI の `ci-cases`) で一部のケースだけを走らせると、`run_tests_compile_to_objects_for_each_target` が `assert!(n.objects * 2 > cases.len())` で落ちる。

run 52187189534 では、`dense_` で選ばれた 18 本は、どの対象でもコンパイルされるか、診断付きで断られた (x86_64-apple-darwin 18、aarch64-apple-darwin 18、x86_64-pc-windows-msvc 15 と断り 3)。比べる相手の `cases.len()` は、絞り込む前の全件 (100 本を超える) だった。

## 再現手順

CI で `ci-shards: misc` と `ci-cases: dense_` を指定する (試験のプログラムの半分未満を選ぶ部分文字列なら何でもよい)。

## 期待される動作

絞り込みのもとでは、選ばれたプログラムをすべての対象でコンパイルし (または断り)、Linux と同じ C の呼び出し規約と機械の対象 (x86_64-apple-darwin) が 1 本も断らないことを確かめて通る。「大半のプログラムがコンパイルできる」は全件についての性質なので、全件を走らせたときだけ確かめる。

## 原因

FEAT-0054 で書いた割合の確認は、試験が全件を走らせる前提だった。FEAT-1047 で `ci-cases` を CI から指定できるようにしたとき、misc の試験をこの絞り込みのもとで走らせることは想定していなかった。絞り込みが sweep のプログラムを 1 本も選ばないときも、「no program compiled or rejected」で落ちる。

## 修正

- [x] 回帰テストを追加: `sweep_checks_the_share_of_compiled_programs_only_over_all_of_them`。run 52187189534 の数は絞り込みのもとでは通り、同じ数を全件として数えると落ちる。1 本も選ばない絞り込みは通り、全件で集計がない対象は落ちる。Linux と同じ規約の対象の断りは、絞り込みの有無にかかわらず落ちる。
- [x] 修正: 確認を `sweep_problems` にまとめ、suite が走らせた本数 (`selected`) を数える。`selected` が全件と等しいときだけ、対象ごとの集計の有無と割合を確かめる。Linux と同じ規約の対象が断らないことは、絞り込みにかかわらず確かめる。絞り込みのないときの確認は、前と同じ。

## メモ

- 2026-12-27: P4-5 の memcheck の dense_ (run 52187189534、c3eb9d1f) で見つかった。valgrind の検査そのものに問題はない (cirkalang-run 16 件で valgrind 32 回、misc の core-run 2 件で 4 回と mir-run-native 1 件で 2 回、エラー 0)。落ちたのはこの試験だけ。
- 2026-12-28: 直した後の `misc` を `ci-cases: dense_`・`ci-memcheck: 1` で流した (run 52190743137、b9663fcd)。fmt・clippy が通り、targets の 7 つの試験 (新しい回帰テストを含む) と、18 本を選んだ sweep が通った。割合を確かめなかったときの行 (`share not checked`) は 8b0f680f で足した。絞り込みのない sweep は、この文書を含む木の全体の実行 (R2) で確かめ、その結果でこのチケットを閉じる。
- 2026-12-28: 絞り込みのない sweep を、直した後の試験で R2 (run 52201850457、ad483be8) が確かめた。`[targets-sweep] 356 passed, 0 failed, 0 skipped` で、対象ごとの行は c3eb9d1f の全体の実行 (run 52178708894) と同じ。`share not checked` の行は出なかった。targets の試験は 7 つとも通った。
