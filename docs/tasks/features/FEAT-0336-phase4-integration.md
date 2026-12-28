# FEAT-0336: Phase 4 の統合・最終の検証・報告 (Phase 4 P4-5)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0328, FEAT-0329, FEAT-0330, FEAT-0331, FEAT-0332, FEAT-0333, FEAT-0334, FEAT-0335
- 設計: [19-dense-simd.md](../../design/19-dense-simd.md)・[15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)・[20-net-http.md](../../design/20-net-http.md)

## 概要

Phase 4 (Antigravity の指示書 `phase4-instructions.md`) の各単位を `feat/phase4` に統合する。最後に、CI の全体・IR の同一性・`ci-bench`・密数値配列のベンチを確かめて、`docs/artifacts/agy-handoff/phase4-report.md` に報告する。`main` へのマージはレビューの合格の後。

## 作業内容

- [x] 単位ごとの統合と CI
- [x] 最終の全体の実行・IR のゲート (既存の実行ファイルが変わらない)・`ci-bench`・`sgemm` と `Q4_0` の GFLOP/s と Rust との比
  - 全体の実行: ad483be8 (Phase 4 の終わりの main) の R2 (run 52201850457)。17 ジョブのうち 16 が成功、`bench` が skip。lane の木は ad483be8 と同じ。
  - IR のゲート: P1 (run 52185357536、c3eb9d1f) を b7cec28c の P2 (run 52179481018) と比べ、同じ 745・変化 55・追加 144・消えたもの 0。変化した 55 本は、どれも Phase 4 の別の修正 (BUG-0123/0124、FEAT-1049、Vulkan の 6ee8e541) の段で動いた (FEAT-0328 のメモ)。`Std.Dense` のカーネルを入れた段で動いたものはない。c3eb9d1f の後の変更は試験と文書だけ。
  - `ci-bench` (P1、24 本、基準 b7cec28c): 時間の比の幾何平均 0.9985、命令数 0.99832、印 0。
  - `sgemm` と `Q4_0` の GFLOP/s と Rust との比: `19-dense-simd.md` §10.4 (run 52144046127)。P1 でも §10.3 の基準を満たした (FEAT-0330。§10.4 とは CPU が違うので、回帰がないことの証明ではない)。
- [x] 掃除と、`AGENTS.md` の差分 0・秘密の検査
  - 2026-12-28 に、レビューの承認の後で掃除した。手元の worktree 38 本と統合済みの枝 34 本、Mac と Windows の作業ディレクトリの `_remote` のうち作ったと確かめられたもの。結果と残したものは報告書の §4。
  - `AGENTS.md` は b7cec28c..ad483be8 で差分 0 行。秘密の検査 (358 コミットの差分とメッセージ) で、`CIRKA_REMOTE_*` の値は 0 件。
- [x] 報告書
  - `docs/artifacts/agy-handoff/phase4-report.md` (git 管理外、2026-12-28、レビューの合格)。

## 受け入れ条件

- [x] 最終の実行が CI で通り、報告書を書く
  - R2 (run 52201850457) と報告書 (上)。
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - P4-5 で足した試験: `dense_scalar_pinned_matches_interp`・`dense_writes_every_element_kind` (`tests/cirkalang.rs`)、BUG-0332 の回帰テスト (`tests/targets.rs`)。R2 で通った。

## メモ

- 2026-12-27: Phase 3 と、その間に直したバグ 7 本を main (b7cec28c) に統合した後に始めた。単位の枝は `feat/phase4` から切る。
- 並行する単位が衝突しないように、番号を先に割り当てる。ADR: P4-1 は 366〜369、P4-2 は 370〜373、P4-3 は 374〜377。バグ: P4-1 は BUG-0282・0283、P4-2 は BUG-0285・0287、P4-3 は BUG-0288・0289。
- 2026-12-27: 単位ごとの統合。どれも GitHub CI で確かめ、レビュー (Antigravity の代わりのセッション) の合格の後に main へ早送りで入れた。main の更新: 191edb3e (BUG-0123・0124)、536bf001 (BUG-0069)、9418a4c5 (BUG-0285)、1921d0b5 (BUG-0290)、936780b7 (FEAT-1047)、271c31ee (第 1 陣: P4-3b の TLS、P4-4a、P4-4d と、それまでに統合した単位)、2eff3f98 (第 2 陣: U4b、P4-4e、BUG-0322)、16846189 (BUG-0329、FEAT-1049、P4-4f・P4-4f2)、c3eb9d1f (第 3 陣: BUG-0287・0330・0331、FEAT-1048、`ir_text`、文書)。各単位の CI はそれぞれのチケットのメモにある。
- 2026-12-27: P4-5 の検証 (すべて GitHub CI)。c3eb9d1f の後の変更は、試験と文書だけ (`crates`・`lib`・`bench`・run の試験・`AGENTS.md` は c3eb9d1f と同じ)。
  - 全体の実行: c3eb9d1f の全体の実行 run 52178708894 (17 ジョブのうち 16 が成功、`bench` が skip)。
  - IR のゲート: P1 (run 52185357536) を b7cec28c の P2 (run 52179481018) と比べた。同じ 745・変化 55・追加 144・消えたもの 0。変化の帰属は FEAT-0328 のメモ。
  - `ci-bench` (P1、24 本、基準 b7cec28c): 時間の比の幾何平均 0.9985、命令数 0.99832、印 0。`sgemm` と `Q4_0` の積は §10.3 の基準を満たした (FEAT-0330 のメモ。§10.4 とは CPU が違うので、回帰がないことの証明ではない)。
  - メモリの検査 (valgrind の memcheck、c3eb9d1f の run 試験):
    - `dense_`: run 52187189534 (`cirkalang-run` の 16 件で 32 回、`misc` の 3 件で 6 回)。赤は BUG-0332 の targets の確認だけで、直した後の `misc` は run 52190743137 (6 回)。
    - `net_`: run 52193857077。21 件のうち成功した 20 件の分で 40 回。`gui_net_together` (`requires: vulkan`) は valgrind のもとで返事を待つ 30 秒の上限を過ぎて落ちた (BUG-0333)。debug の実行では終わるまで valgrind の誤りの報告はなく、release は未実施で、返事を受け取る経路はこの試験では valgrind のもとで通っていない (TCP の往復そのものは `net_tcp`・`net_http_*` などが通った)。
    - `c_helper_`: run 52194696812 (4 件で 8 回)。`c_long_long`: run 52195916900 (1 件で 2 回)。`stack_args_c_tail_call`: run 52192138231 (1 件で 2 回)。`do_statement_match`: run 52196278829 (1 件で 2 回)。
    - `gui_sdl_decode`: run 52197432582 (1 件で 2 回)。`gui_headless_audio`: run 52197919782 (1 件で 2 回)。`show_invalid_utf8`: run 52199737909 (1 件で 2 回)。`vulkan_image_`: run 52199351135 (2 件で 4 回)。
    - どれも valgrind の誤りは 0。最初の一覧の `v010/net_`・`v010/c_` は、`cirkalang-run` の試験名に版のディレクトリが付かないので 1 件も選ばなかった (run 52188972636・52190556047、valgrind 0 回)。
  - 新しい試験: `dense_scalar_pinned_matches_interp` と `dense_writes_every_element_kind` (run 52189307190、valgrind は FEAT-0328 のメモ)、BUG-0332 の回帰テスト。
  - 最終の全体の実行・掃除・報告書は、この文書を含む木の全体の実行 (R2) の後に書き、この項はその結果で閉じる。
- 2026-12-28: R2 (run 52201850457、ad483be8) が通り、main を ad483be8 に早送りした (02:24 UTC)。件数の増減は run 52178708894 から 3 行だけで、P4-5 で足した試験の分 (`cirkalang` 69 → 71、`targets` 6 → 7、`@harness-cases` 3891 → 3895)。skip の行・VUID の行・TSan (`[tsan]` 49 passed)・dense-simd の 8 群は同じ。続いて掃除をし、報告書を書いた。BUG-0327 の枝は最終の main をマージし (8e0c1c2e)、このチケットを閉じる文書のコミットとともに全体の実行を通してから main に入れる。
