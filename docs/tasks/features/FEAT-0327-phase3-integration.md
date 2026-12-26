# FEAT-0327: Phase 3 の統合・最終の検証・報告

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0314, FEAT-0315, FEAT-0316, FEAT-0317, FEAT-0318, FEAT-0319, FEAT-0320, FEAT-0321, FEAT-0322, FEAT-0323, FEAT-0324, FEAT-0325, FEAT-0326
- 設計: [17-selfhost.md](../../design/17-selfhost.md)・[18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の各単位を `feat/phase3` に統合し、最後に CI の全体・IR の同一性・性能を確かめて、`docs/artifacts/agy-handoff/phase3-report.md` に報告する。`main` へのマージは Antigravity の最終のレビューの後。

## 作業内容

- [x] 単位ごとの統合と CI
- [x] 最終の全体の実行・IR のゲート・性能の比較
- [x] 掃除 (worktree・ビルドの生成物) と `AGENTS.md` の差分 0・秘密の検査
- [x] 報告書

## 受け入れ条件

- [x] 最終の実行が CI で通り、報告書を書く
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-25: 第 1 陣を統合した: BUG-0213 (結果の多い関数の末尾呼び出しを明示の `sret` に)・BUG-0214 (CI のメモリの上限と、ハーネスの出力の上限)・BUG-0220 (`Float` の表示が 64 バイトで切れる) と、FEAT-0319 (シェル)・0320 (電卓)・0321 (エディタ)・0322 (チェス)・0324 (ソリティア)。候補を GitHub CI の全体で確かめてから、feat/phase3 をその候補へ進めた。残り: FEAT-0323 (麻雀)・0325 (ダンジョン)・0314〜0318 (セルフホスト)。
- 2026-12-26: 最終の検証 (すべて GitHub CI)。
  - 最終の全体の実行: run 51879224758 (候補 5、3b1e09f6)。13 ジョブすべて成功、apps 530 (セルフホストの固定点のテストを含む)。
  - IR のゲート: run 51879474465。基準 main 7d9bbee6 (`IRHASH-TOTAL 407 6 8637f1e6aed51e2f`) に対し、既存の 788 のうち同一 776・変化 12・
    追加 10・削除 0 (`IRHASH-TOTAL 412 6 5acedce2a47b7510`)。変化した 12 (fannkuch-redux/plain.hs・n-body/own.chs・achc の expr_parser・
    type_lits・v005 の http_echo・os_tool・v006 の linalg、それぞれリリースとデバッグ) は、BUG-0213 を合わせた直後の木 77c35955 の
    ゲート (run 51881933175) で同じハッシュになり、そこから最終までは既存の IR が 1 つも変わらない。すべて BUG-0213 の `sret` による。
    追加の 10 は、この Phase で足した v010 の実行テスト 5 本。
  - 速さ: `ci-bench` run 51879474465 (基準 main 7d9bbee6)。24 本、時間の比の幾何平均 1.009、命令数の比の幾何平均 1.0059 (22 本は完全に
    同じ)。印は `session.cirka`・`session.cirka-direct` だけで、IR は基準と同一 (スレッドによる揺れ、BUG-0205)。
  - ブートストラップの計測: run 51873878534 (FEAT-0318 のメモ)。Stage 0 のセルフホストの `-O2` のビルドの約 500 秒は BUG-0281 に起票した。
  - 掃除: 統合した worktree と枝 (feat/p3a-*・fix/bug-0212・fix/bug-0250・fix/bug-0253・fix/bug-0255・fix/bug-0271・feat/p3b-dungeon・
    feat/p3b-mahjong と、それ以前に統合した枝) と診断用の一時の木を消した。所有者の fix/bug-0069・0123・0124 と
    `docs/artifacts/docker-target*` には触っていない。
  - `git diff 7d9bbee6 feat/phase3 -- AGENTS.md` は 0 行。全コミットの差分とメッセージの秘密の検査 (`CIRKA_REMOTE_*` の値・IP・
    ホームのパス) は 0 件。
  - 報告書: `docs/artifacts/agy-handoff/phase3-report.md`。main への統合・push・タグは、Antigravity の最終判定の後に行う。
