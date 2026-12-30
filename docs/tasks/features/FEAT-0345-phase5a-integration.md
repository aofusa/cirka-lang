# FEAT-0345: Phase 5A の統合・最終の検証・報告 (Phase 5A U8)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0338, FEAT-0339, FEAT-0340, FEAT-0341, FEAT-0342, FEAT-0343, FEAT-0344
- 設計: [22-games-2d.md](../../design/22-games-2d.md) (ADR-390〜395)

## 概要

7 本のゲームの統合、最終の検証、報告。Mac で 7 本の実機の確認。Windows は完了の条件 (22 §10 の 1〜3) まで。フレームの時間の統計。報告書。

## 作業内容

- [x] Mac で 7 本の実機の確認 (窓の絵・再生・ベンチ・見本の音。無人の形)
  - 無人の形 (22 §10)。窓の絵・再生の app・ベンチ・見本の音を確かめた。
  - 未確認: 窓の目視・手の入力 (マウス・キー)・ゲーム自身の音 (下のメモ、22 §10、報告書)。所有者の任意の手動の確認の対象。
- [x] Windows の完了の条件 1〜3 の確認
  - 22-games-2d.md §10「U8 の Windows の結果」。
- [x] フレームの時間の統計 (報告のみ)
  - 16-performance.md §4.4。
- [x] 報告書。Windows の窓は未確認と書く
  - `docs/artifacts/agy-handoff/phase5a-report.md` (git 管理外)。
- [x] 所有者の手動の確認の手順表 (7 本、各 10 分ほど。**任意**で、完了の条件ではない)
  - 22-games-2d.md §10「所有者の任意の手動の確認」。
- [x] BUG-0334 の結果の反映 (16-performance.md)
  - 結果は §4.3 にある (揺れを超える遅れは見つからなかった)。§4.4 が参照する。

## 受け入れ条件

- [x] 7 本のゲームのチケットがすべて done
  - FEAT-0338〜0344 は done。
- [x] Mac の実機で 7 本が動き (窓の絵・再生・ベンチ・見本の音。無人の形)、結論が報告書にある
  - 窓の絵は 7 本とも参照と画素まで同じ。
  - 未確認: 窓の目視・手の入力・ゲーム自身の音 (22 §10 と報告書)。
- [x] 全体の CI が成功し、リーク 0
  - 全体の実行 52746090960 (main 91a4c170) が成功。実行テストはリークチェック有効が既定。
- [x] Windows の完了の条件 1〜3 が満たされ、最終の報告に「Windows の窓は未確認」と書いてある
  - 22 §10 と報告書。
- [x] どの文書・コード・素材にも既存の作品の名前がない
  - 名前の検査 (下のメモ)。
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - 試験 `every_game_is_in_the_cross_lists_and_the_mac_smoke`。全体の実行 52785849660 (ba1ec692) が成功。

## メモ
- 2026-12-30: Mac の 7 本の確認。全体の実行 52746090960 (main 91a4c170) の成果物 `cross-macos` で、`scripts/mac-gui-smoke.sh` を無人で動かした (14:35 UTC に始め、20 本が通り 321 秒。MoltenVK 1.4.2、Apple clang 17.0.0)。7 本とも、窓の絵と CPU の参照を Mac で `png-compare.py` で比べ、違う画素は 0。再生の app は 27・34・38 ケースが通った。`bullet_hell_bench` は `total` が median 271、p99 1132、max 1328 µs。`gui_audio_tone` は 48000 標本を送り、再生を報告した (誰も聴いていない)。確かめていないのは、窓が画面に見えたか、手の入力、ゲームの自分の音。結果は 22 §10。
- 2026-12-30: Windows の確認 (14:46〜14:49 UTC)。同じ全体の実行の `cross-windows-tests` を実機で `scripts/win-run-tests.ps1` で動かし、`379 run: 379 passed, 0 failed, 0 skipped` (一覧は 379 行、`# skipped` なし)。標準エラーは 24 件を `.stderr` と比べて 24 件が同じ、違いは 0。「`.stderr` のない出力」の 1 行 (`solitaire_cui-won`) は遠隔の道具の `log:` の行で、プログラムの出力ではない。条件 2 は 7 本の `gui/<ゲーム>_sdl.exe` の取り込み (DLL 3 つ、C ランタイムなし、`vulkan-1.dll` の関数 91、ok 91・not-ok 0)。**Windows の窓は未確認。**
- 2026-12-30: CI。全体の実行 52746090960 が成功。IR の門 52747200379 は基準 52691869424 と同一。ベンチの実行 52773207574 (`ci-bench`、91a4c170 を同じ木と比べた、`ci-shards: none`) が成功し、`bench: bullet-hell` と `bench: sprites` の値を 16-performance.md §4.4 に記録した (lavapipe の CPU の値で、目安)。
- 2026-12-30: 名前の検査。方法: 7 つのジャンルの題名・登場人物・作った会社の名前 69 個の一覧 (git の外) を、main 91a4c170 の追跡しているファイルに、単語の全体・大文字小文字を区別せず `git grep -F` で当てた。結果: 1 件。取り込んだ GHC の試験の著作権表示の中の人名 (`tests/achc/compat/ghc/simplCore/T3591.hs`、BSD-3-Clause で、表示がライセンスの条件) で、作品の名前ではない。直すものは 0。
- 2026-12-30: テスト `every_game_is_in_the_cross_lists_and_the_mac_smoke` (`tests/cross_build.rs`) を足した。ゲームの名前を書かず、`apps/games-core/*/gui/sdl` と `*/cui` から探して、`GUI_GAMES`・`CUI_GAMES`・`build-win-tests.sh` のリンクの一覧・`mac-gui-smoke.sh` の `<ゲーム>_sdl` と `<ゲーム>_reference` を確かめる。このセッションではビルドしていないので、CI が初めてコンパイルする (最初の実行の結果で、この項を更新する)。
- 2026-12-30: 全体の実行 52785849660 (`feat/p5-u8` ba1ec692、`ci-cross: windows-tests,macos-runtime`) が成功。前回の全体の実行 52746090960 と組ごとの件数を比べ、差は misc の libtest 242 → 243 (上の試験) だけ。合計 2132 通過・0 失敗・18 無視。クロスの検査は Windows が ok 91、Mac が ok 11 で、行は前回と同じ。レビューが Phase 5A の最終として合格とし、main を ba1ec692 へ早送りした。Phase 5A は完了。
