# BUG-0354: 偽の clang を書いた直後に起動する試験が、まれに「Text file busy」で落ちる

- 状態: done
- 重大度: minor
- 発見箇所: CI 53118158799 (FEAT-0347 の統合 73431599 の 2 回目の全体の実行) の `unit`、`cirka-driver` の `native::tests::the_mingw_link_returns_what_its_runs_said` (2027-01-01 の定期確認 7)
- 関連: BUG-0352, FEAT-0347

## 現象

`the_mingw_link_returns_what_its_runs_said` が `Text file busy (os error 26)` で落ちた。
試験の補助 `stand_in_clang` (`crates/cirka-driver/src/native.rs` の試験) が偽の clang (シェルの台本) を書き、すぐに `link_mingw` がそれを `run_tool_said` で起動する。
この試験は BUG-0352 のもので、main にもある。その実行の統合と main の間で、crates の差は 0 だった (FEAT-0347 の R5 とは関係ない)。

## 再現手順

競合なので、ふつうは再現しない。
同じ状態は、台本を書き込み用に開いたまま起動すると作れる (回帰テスト `a_stand_in_clang_is_started_only_when_no_writer_is_left`)。

## 期待される動作

偽の clang を使う試験が、競合で落ちない。

## 原因

- `std::fs::write` が台本を書き込み用に開いている一瞬に、同じテストのプロセスの別のスレッドが子を fork すると、子は exec するまでその記述子の写しを持つ (`O_CLOEXEC` は exec のときに閉じる)。
- 写しが 1 つでも開いている間、Linux はそのファイルの起動を ETXTBSY で拒む。
- 製品の `clang_version_text` には同じ理由の再試行があるが、`run_tool_said` にはない。
- 製品が起動するのは書いたばかりのファイルではないので、製品は変えない (定期確認 7 の指示)。

## 修正

- [x] 回帰テストを追加: `a_stand_in_clang_is_started_only_when_no_writer_is_left` (Linux)。
  - 台本を書き込み用に開いたまま起動すると ETXTBSY になる。
  - 探りは、書き手がいなくなるまで待つ (書き手を閉じる 200 ms より前に戻らないことを時間で確かめ、試験の起動は、書き手を閉じるスレッドを待つ前に行う。待たない補助ではこの試験が落ちる)。
  - 探りでは台本の本体が動かず、本体は試験の起動でだけ動く。
  - ファイルを書き込み用に開いたまま起動できる核では競合がないので、そのときは待たずに戻ることだけを確かめる。
- [x] 修正 (試験だけ):
  - `stand_in_clang` の台本の `#!/bin/sh` の次の行 (`case`) が、`--stand-in-probe` に本体の前で 0 で答える。ほかの最初の引数は、状態 0 のまま本体へ進む。
  - 補助は台本をその引数で起動し、ETXTBSY (errno 26) のときだけ 20 ms おきに最大 5 秒まで起動し直してから返す (`wait_until_startable`)。
  - 一度起動できれば写しは残っておらず、新しくもできないので、試験の起動は ETXTBSY にならない。
  - 同じテストのバイナリの `apple_clang_is_asked_once` も `stand_in_clang` を使う (製品の `clang_version_text` の約 100 ms の再試行に頼らない)。
  - 製品の `run_tool_said` は変えない。

## メモ

- 2027-01-01: 定期確認 7 の指示で起票し、修正した (`feat/p5-r5b1` の上。FEAT-0347 の R5 と一緒に main に入る)。
  - 確認は、この頭の CI の `lint,unit` の実行。番号は FEAT-0347 の次の閉じる docs に書く。
  - 同じ形の補助 (書いた台本をすぐ起動する試験) は、ほかのクレートと `tests/` にもある。レビューが挙げた場所は BUG-0355 に書いた (まだ落ちた記録はない)。
- 2027-01-01: レビュー 1 (PASS_WITH_MINORS) の指摘 4 つを直した: 回帰テストが待つことを確かめる、Apple の試験も補助を使う、探りの行を `case` にする、FEAT-0347 のメモの言い方。
