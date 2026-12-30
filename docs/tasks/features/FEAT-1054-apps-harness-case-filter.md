# FEAT-1054: apps のハーネス (`tests/apps.rs`) が `ci-cases` (`CIRKA_TEST_FILTER`) で走らせるケースを絞る

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: なし
- 関連: FEAT-0344
- 設計: [10-testing.md](../../design/10-testing.md) §6

## 概要

CI の `ci-cases: <文字列>` は、統合テストの組に `CIRKA_TEST_FILTER` を渡し、名前にその文字列を含むケースだけを走らせる (`ci.yml` の `CIRKA_TEST_FILTER: ${{ matrix.cases }}`、`cirka-testkit` の `run_cases`)。apps の 4 つの組 (`apps`・`apps-gui-1`・`apps-gui-2`・`apps-gui-3`) のハーネス `tests/apps.rs` は、この変数を読まないので、絞り込みが効かない。10-testing.md §6 は、この制限を「`apps` は自分のハーネスが絞り込みを読まないので対象外」と書いている。

- u7a-checkc (実行 52684250532、FEAT-0344 U7a) は、`ci-shards: apps-gui-2` と `ci-cases: mahjong/gui` で流した。それでも組の 55 件がすべて走り、`apps_gui_2` は 610.35 秒かかった。確かめたかった `mahjong/gui` のケースは 3 件 (`#fmt`・`#lint`・`#test`) だった。
- FEAT-0344 の U7b・U7c・U7w は、同じ組を何度も流す。絞れれば、1 回あたり約 10 分を縮められる。

`tests/apps.rs` のエントリ (`<ラベル>#fmt`・`#lint`・`#test`・`#cases`・`#build`・`<ラベル>/<ケース>`) を、ほかのハーネスと同じ絞り込みに通す。起票の時点では、ハーネスが変数を読まないと考えていたが、実際は読んでいた (メモ参照)。原因は計画 (`scripts/ci-plan.py`) が apps の 4 つの組の `cases` を空にしていたことだった。

## 作業内容

- [x] `scripts/ci-plan.py` が、`ci-cases` を apps の 4 つの組にも渡す (`cases` の条件から `n not in NO_VALGRIND` を外す。`valgrind` の条件と `NO_VALGRIND` は、apps のハーネスが自分で valgrind を動かすので、そのまま)。これで `matrix.cases` が `CIRKA_TEST_FILTER` と `Counts` の `--require-cases` に届く
- [x] 必須の一覧 (`REQUIRED_GUI`・`REQUIRED_REST`) は、今のまま `check_half` が `run_suite` の前に、見つけたプロジェクトで確かめる (変えない)。絞るのは `run_suite` (`run_cases`) の中のケースだけである
- [x] 絞った実行で 1 つのケースも走らなければ赤にする。10-testing.md §6 の「何も走らなかった実行は通さない」から `apps` の除外を外し、理由 (エントリが `run_suite` の絞り込みを通ること、計画が apps の組にも `ci-cases` を渡すので `--require-cases` が効くこと) を書く
- [x] `ci.yml` と `ci-plan.py` の `ci-cases` の説明を、apps の組も絞ることに合わせる (動作は変えない)
- [x] `tests/cross_build.rs` の `ci_cases_sets_the_case_filter_and_ends_the_full_run` を合わせる (`lint`・`unit`・`runtime` だけが空、apps の 4 つは `net_tls_`)

## 受け入れ条件

- [x] 計画のテスト (`tests/cross_build.rs`): `ci-cases` を付けると、`lint`・`unit`・`runtime` 以外のすべての組 (apps の 4 つを含む) に `cases` が入る。`ci-memcheck` だけのときは、apps の組の `cases` も `valgrind` も空のまま
- [x] CI: `ci-shards: apps-gui-2` と `ci-cases: mahjong/gui` の実行で、`mahjong/gui` のエントリだけが走る (件数をメモに書く)。当たるケースのない文字列での実行は、`Counts` で赤になる (expect red)
- [x] 絞らない全体の実行で、apps の 4 つの組の件数が変わらない
- [x] `scripts/ci.sh` が通る

## メモ

- 2026-12-30 起票。u7a-checkc (52684250532) の apps-gui-2 のログは `[apps-gui-2] 55 passed, 0 failed, 0 skipped` と `finished in 610.35s` だった。run の commit には `ci-shards: apps-gui-2` と `ci-cases: mahjong/gui` の 2 行があった。`tests/apps.rs` には、`CIRKA_TEST_FILTER` を読む所がない (grep で 0 件)。実装は軽量のモデルで、BUG-0340 の IR の門が済んだ後に行う (レビューの決定)。
- 2026-12-30 前提の訂正: `tests/apps.rs` の `run_projects` はエントリを `run_suite` に渡し、`run_suite` は `cirka_testkit::run_cases` を呼ぶ。`run_cases` (`crates/cirka-testkit/src/lib.rs`) は `CIRKA_TEST_FILTER` を名前の部分文字列として読み、合うケースだけを残す。つまりハーネスは絞り込みをすでに読んでいて、`ci-cases` が apps の組を絞れなかった原因は、`scripts/ci-plan.py` が apps の組の `cases` を空にしていた (9d3100ca) ことだけだった。上の起票のメモの「grep で 0 件」は、`CIRKA_TEST_FILTER` の名前を `tests/apps.rs` の中で探しただけで、`run_suite` の先を見ていなかった。このため作業を最小にした (コミット 98bdc680: `ci-plan.py` の `cases` の条件、`ci-cases` のテスト、説明)。`tests/apps.rs` のコードは変えない。ブランチ `feat/p5-f1054` (86278f39) に、`select_entries`・`found_half` と単体のテストを足した最初の大きい版がある (`run_cases` と `check_half` の重複なので使わない)。
- 2026-12-30 CI (81b0cc9d)。数は、取ってきたログの組ごとの行 (`[組] P passed, F failed, S skipped`)・libtest の `test result:` の行・totals の `@harness-cases` を grep と Python で数え、統合の全体の実行 integ3-full (52691766529) と比べたもの。f54-b (52713371660、`ci-shards: apps-gui-2` と `ci-cases: mahjong/gui`) は緑: `[apps-gui-2] 4 passed, 0 failed, 0 skipped` (絞らないと 55)、`[apps-tests]` の行は `apps/games-core/mahjong/gui: 93 passed, 0 failed` の 1 つだけ、`@harness-cases 4 0 0`、libtest は `1 passed; … 7 filtered out`。f54-c (52715630971、当たるケースのない `ci-cases: no-such-case-f1054`、expect red) は狙いどおり赤: `test (apps-gui-2)` の `Counts` の段が `test-counts: ci-cases: 'no-such-case-f1054' matched no case that ran in this shard` を出し、`[apps-gui-2] 0 passed, 0 failed, 0 skipped`・`@harness-cases 0 0 0` だった。f54-a (52713317360、`lint`・`unit`・`misc`・`apps` を絞らずに) は緑: `[apps] 656 passed, 0 failed, 0 skipped` (integ3-full と同じ)、misc の組ごとの件数と libtest (241 passed・9 ignored) も同じ、unit は 61 個のテストの実行ファイルで 1352 passed (同じ)、`ci_cases_sets_the_case_filter_and_ends_the_full_run ... ok`。残る GUI の 3 つの組 (apps-gui-1〜3) を絞らずに流した件数と `scripts/ci.sh` の全体は、main に入れる前の全体の実行で確かめる。
- 2026-12-30 完了 (main 91a4c170 に統合済み。マージは d02e677d、コミットは `git log d02e677d^1..d02e677d^2`)。作業内容は 98bdc680 の差分で確かめた (`ci-plan.py` の `cases` の条件から `NO_VALGRIND` を外した、`ci.yml` と `ci-plan.py` の説明、`10-testing.md` §6 の apps の除外を外した、`cross_build.rs` の `ci_cases_sets_the_case_filter_and_ends_the_full_run` を `lint`・`unit`・`runtime` だけが空に直した。`tests/apps.rs` はコメントだけ)。受け入れ条件: 計画のテストは f54-a (52713317360) で通った。f54-b (52713371660) は `mahjong/gui` の 4 エントリだけが走り、f54-c (52715630971) は当たらない文字列で `Counts` が赤になった。絞らない全体の実行 52746090960 (91a4c170) は全部緑で、apps 656・apps-gui-1 62・apps-gui-3 56 は前の全体の実行 52691766529 (b6b0fe22) と同じ件数、apps-gui-2 は 55 → 87 (麻雀の GUI の新しい 32 エントリ: `mahjong/gui/headless` 5 エントリ (#fmt・#lint・#test・#build・#cases) と 23 ケース、`mahjong/gui/sdl` 4 エントリ)。`scripts/ci.sh` の内容は、この全体の実行の全ジョブが緑であることで満たした。IR の門 52747200379 は 2263 行すべてが基準 52691869424 と同じ。
