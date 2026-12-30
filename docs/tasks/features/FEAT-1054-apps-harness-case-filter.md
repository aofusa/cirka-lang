# FEAT-1054: apps のハーネス (`tests/apps.rs`) が `ci-cases` (`CIRKA_TEST_FILTER`) で走らせるケースを絞る

- 状態: in-progress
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

`tests/apps.rs` に、ほかのハーネスと同じ絞り込みを入れる。

## 作業内容

- [ ] `tests/apps.rs` が `CIRKA_TEST_FILTER` を読む。空でなければ、名前にその文字列を含むケースだけを走らせる。名前は、結果の行に出る名前 (`apps/games-core/mahjong/gui#test` など) とする。4 つのテスト (`apps`・`apps_gui_1`・`apps_gui_2`・`apps_gui_3`) のすべてで同じにする
- [ ] 必須の一覧 (`REQUIRED_GUI`・`REQUIRED_REST`) は、絞る前に見つけたプロジェクトで、今と同じに確かめる (`check_half` が `require_labels` に渡すのは、走ったケースではなく、見つけたプロジェクトの名前である)。絞るのは、その後のケースだけにする。絞らないときの件数は変えない
- [ ] 絞った実行で 1 つのケースも走らなければ、赤にする。10-testing.md §6 の「何も走らなかった実行は通さない」から `apps` の除外を外し、apps の組も `Counts` の `--require-cases` の見張りに入れる (`ci.yml` の `Counts` のステップは、`CASES` があれば、すでにどの組にも `--require-cases` を渡している。apps の組で 0 件が起きうるようになるだけである)
- [ ] `ci.yml` と `ci-plan.py` の `ci-cases` の説明を、apps の組も絞ることに合わせる

## 受け入れ条件

- [ ] `tests/apps.rs` の単体のテスト: 絞り込みの文字列によるケースの選び方 (含む・含まない・空の文字列は絞らない) と、絞っても、必須のプロジェクトが欠ければ赤になること
- [ ] CI: `ci-shards: apps-gui-2` と `ci-cases: mahjong/gui` の実行で、`mahjong/gui` のケースだけが走る (件数をメモに書く)。当たるケースのない文字列での実行は、`Counts` で赤になる (expect red)
- [ ] 絞らない全体の実行で、apps の 4 つの組の件数が変わらない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-30 起票。u7a-checkc (52684250532) の apps-gui-2 のログは `[apps-gui-2] 55 passed, 0 failed, 0 skipped` と `finished in 610.35s` だった。run の commit には `ci-shards: apps-gui-2` と `ci-cases: mahjong/gui` の 2 行があった。`tests/apps.rs` には、`CIRKA_TEST_FILTER` を読む所がない (grep で 0 件)。実装は軽量のモデルで、BUG-0340 の IR の門が済んだ後に行う (レビューの決定)。
