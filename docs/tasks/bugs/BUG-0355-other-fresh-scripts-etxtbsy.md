# BUG-0355: 偽の道具を書いた直後に起動するほかの試験も、「Text file busy」で落ちうる

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0354 のレビュー 1 (2027-01-01)
- 関連: BUG-0354

## 現象

BUG-0354 と同じ形の試験 (偽の道具の台本を書き、すぐに起動する) が、ほかのクレートと `tests/` にある。
まだ落ちた記録はないが、同じ競合で `Text file busy (os error 26)` になりうる。
レビューが挙げた場所 (2027-01-01 の `feat/p5-r5b1` の行番号):

- `crates/cirka-smt/src/lib.rs` 934〜953 (z3 の包み)
- `tests/macos_link.rs` 1336 (その試験の `stand_in_clang`。リンクが `run_tool` で起動する)
- `tests/dist.rs` 2753 (`fake_readelf`)
- `tests/apps.rs` 2704
- `tests/cross_build.rs` 453・1884・6918・15393
- `tests/remote_script.rs` 152

`crates/cirka-bindgen/src/lib.rs` 280〜298 (`resource_of`) には約 100 ms の再試行がある。

## 再現手順

競合なので、ふつうは再現しない。
レビューは、6 つのスレッドが `/bin/true` を fork し続ける中で台本を書いてすぐ起動し、933 回の起動で 62 回 ETXTBSY になることを Python で確かめた。
BUG-0354 の探りを使うと、525 回で 0 回だった。

## 期待される動作

偽の道具を使う試験が、競合で落ちない。

## 原因

BUG-0354 と同じ。
台本を書き込み用に開いている一瞬に、同じテストのプロセスの別のスレッドが子を fork すると、子は exec するまでその記述子の写しを持ち、その間 Linux はファイルの起動を拒む。

## 修正

- [x] 回帰テストを追加
- [x] 修正 (試験だけ): 各試験のクレートに、BUG-0354 の `stand_in_clang` と同じ探り (ETXTBSY のときだけ再試行する) を持つ補助を置いて使う。または、台本を別のプロセスに書かせて、試験のプロセスに書き込み用の記述子が一度もできないようにする。

台本の書き方 (2027-01-01 の決定): BUG-0354 の探りは写さず、試験のプロセスが台本を書き込み用に開かないようにした。

- `tests/lib.rs` の `write_executable(path, text, mode)`: 文面を子の `sh` の標準入力へ渡す。子が `path` の隣の仮の名前に書き、`chmod` して、`mv -f` で `path` に改名する (`path` が通常のファイルか無いことが前提。シンボリックリンクは書き通さず置き換える。ディレクトリは `mv` の前に `<path> is a directory` で拒む) (`sh -c` 1 回、パスは `"$1"`、モードは `"$2"`)。試験のプロセスが持つのはパイプの記述子だけである。子が終わるまで待ち、子が失敗したらパスと子の標準エラーを付けて panic する。
- `tests/` の各場所 (`macos_link.rs` の `stand_in_clang`、`dist.rs` の `fake_readelf` と `llvm-lipo-23` の写し、`apps.rs` の `script`、`remote_script.rs` の偽の `ssh`/`rsync`/`scp`、`cross_build.rs` の偽の `docker` 2 つ・`check_outputs` の台本・`put_executable` (旧 `make_executable`)・`products_repo` の 2 つの台本) は、書き込みと権限の設定をこの補助の呼び出しに替えた。
- main の R6b (ci-z3) から入った `cross_build.rs` の `ci_docker_run` の偽の `docker` (`ci-docker.sh` がすぐ起動する) も、main を取り込んだ後でこの補助に替えた。同じく入った `ci_docker_mounts_the_z3_read_only_and_names_it_only_with_ci_z3_dir` の偽の `z3` (マウントされるだけで起動しない) と、`dist.rs` の `bad.pins.toml` (実行しない) は変えていない。
- `cirka-smt` と `cirka-bindgen` の試験は、クレート内の試験から `tests/` を使えないので、同じ補助の私的な写しを試験モジュールに置いた。
- 変えなかった場所: `crates/cirka/tests/fmt_cli.rs` と `lint_cli.rs` (起動しないファイルの権限だけ)、`tests/apps.rs` の `executable` (権限を読むだけ)、`tests/dist.rs` の `archives_are_the_same_bytes_...` (mtime のために開くだけで、起動しない)、`tests/remote_script.rs` と `tests/dist.rs` の `step.sh` などの `bash` に渡す台本 (exec されない)、`cirka-driver/src/native.rs` の `stand_in_clang` (BUG-0354 で直した)、製品のコード。
- 回帰試験: `tests/harness_selftest.rs` の `write_executable_is_never_text_file_busy` (6 スレッドが `/bin/true` を fork し続ける中で 300 回書いて起動し、ETXTBSY 0 回と出力の一致を確かめる)、`write_executable_sets_the_mode_and_leaves_nothing`、`write_executable_panics_with_the_path` (補助自身のメッセージがパスで始まることを `catch_unwind` で確かめる)、`write_executable_refuses_a_directory` (レビュー 1 の指摘 3)。

## メモ

- 2027-01-01: BUG-0354 のレビュー 1 の指摘 2 で起票した。BUG-0354 は `cirka-driver` の試験だけを直した (定期確認 7 の指示の範囲)。
- 2027-01-01: 補助と各場所を実装した。ビルド・試験は CI で確かめる (この作業では cargo を走らせていない)。
- 2027-01-01: レビュー 1 は PASS_WITH_MINORS (指摘 4 件: panic の試験がパスを子の標準エラーからも拾う、ストレス試験の panic 時にスレッドが止まらない、通常のファイルでない対象の扱い、`resource_of` の古いコメント)。CI の実行 53134327374 は緑。修正 1 で 4 件とも直した (ビルド・試験は CI で確かめる)。
- 2027-01-01: レビュー 2 は PASS_WITH_MINORS (残りは状態とチェックの記録だけ)。main 25d23e90 を取り込んだ (91404a58) 後、R6b の `ci_docker_run` の偽の `docker` も補助に替えた (ffd202c8)。CI 53141620099 (lint・unit・misc・apps) は全部 success: unit 1430/0/1、misc 498/0/10 (R6b の最後の実行の 494 に、この修正の試験 4 つ)、apps 13/0/0。ETXTBSY の行はない。
- 2027-01-01: 定期確認 8 の統合 (main に R6a・R7a・BUG-0355) で、R7a の `tests/cross_build.rs` の `write_fake_rust` の偽の `rustc`・`cargo` (`dist-products.sh` がすぐ起動する。BUG-0355 の枝には無かった) も補助に替えた。統合した木に残る 0o7xx の権限の設定は、起動しないもの (R6b の偽の `z3`・ディレクトリの権限) と BUG-0354 の `stand_in_clang` だけである。
