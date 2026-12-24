# FEAT-0300: 第一段階の評価と CirkaLang v0.1.0 仕様

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0132, FEAT-0263
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md)

## 概要

aCHC の評価と CirkaLang v0.0.x の評価をもとに、v0.1.0 の言語仕様を確定する。

## 作業内容

- [x] 評価の統合
      (根拠: [12-cirkalang.md](../../design/12-cirkalang.md) §9.0。優先順位の軸 (性能・GC なしのメモリ安全・証明・効果・実用性) と aCHC の軸ごとに、第一段階で分かったこと・足りなかったこと・第二段階の答えをまとめた。
      入力は §8 の各版の評価・[achc-evaluation.md](../../design/achc-evaluation.md) (FEAT-0132)・[bench-report.md](../../design/bench-report.md)・各版のリリースチケット)
- [x] v0.1.0 言語仕様 (表層構文の刷新は FEAT-0303。v0.1.0 は AI-First 構文の初版とし、以後その構文への改修は v0.1.X)
      (根拠: `docs/design/cirkalang/spec-v0.1.0.md` (a58c9c0、健全性の修正の反映は 218e6e2・4b61059)。設計判断は ADR-151〜ADR-179、12-cirkalang.md §9.1 の設計判断 34〜45。
      未決事項の結論は spec §10、v0.1.X に送るものは §11)
- [x] プロトタイプから引き継ぐもの/作り直すものの整理
      (根拠: [12-cirkalang.md](../../design/12-cirkalang.md) §9.0.1 の表。部品ごとに、v0.1.0 で引き継ぐもの・改めるもの・作り直すものと、v0.1.X 以降に送るものを書いた)

## 受け入れ条件

- [ ] v0.1.0 仕様がレビュー済み
- [x] テストを追加し `scripts/ci.sh` が通る
      (根拠: GitHub CI の run 51152652665 (bb451a2、全ジョブが成功。ハーネス 2466 件が成功・失敗 0・スキップ 15、cargo のテスト 1016 件が成功・失敗 0・無視 4))

## メモ

- 終了コード (BUG-0050): 共通ランタイムは `exit` のコードを 0〜255 ならそのまま、ほかは 255 で終える (05-runtime.md §7。v0.0.7 までは
  下位 8 ビットで、256 が成功になった)。v0.1.0 では終了コードの型 (`Int` のままか、範囲の型・`ExitCode` のような型か) と、シグナルに
  よる終了 (ランタイムの `cirka_exit_signal`。aCHC の `exitWith` が使う) を std に出すかを決める。
- 終了コード (BUG-0050) の決定 (FEAT-0307): 終了コードの型は `Int` のままにし、0〜255 はそのまま、ほかは 255 で終える。シグナルによる終了
  (`cirka_exit_signal`) は標準ライブラリに出さない。終了の型 (`ExitCode`) と標準ライブラリの設計は FEAT-0301 (v0.1.X)。spec-v0.1.0.md §5.3・§10。
- 評価の統合と引き継ぎの整理 (Phase 1-4、Unit DF3): 12-cirkalang.md §9.0・§9.0.1 に書いた。aCHC の後期の評価 (FEAT-0164) は todo で、統合が反映するのは前期 (FEAT-0132) まで (§9.0 の 7)。
- 未完了: 受け入れ条件の「v0.1.0 仕様がレビュー済み」だけが残る。Phase 1-4 のレビュー (Antigravity) を待つ。`scripts/ci.sh` は通った。状態は in-progress のまま。
